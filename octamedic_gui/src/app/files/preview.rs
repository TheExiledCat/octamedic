use std::{
    fs,
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use octamedic_core::{data::instrument::OctamedicInstrument, import::sample::ImportSettings};

use crate::app::files::load_instrument::preview_bytes;

// a file this big wouldn't be worth the memory to hear a bit of it
const MAX_BYTES: u64 = 128 * 1024 * 1024;

struct Request {
    id: u64,
    path: PathBuf,
    settings: ImportSettings,
}

struct Answer {
    id: u64,
    outcome: Result<OctamedicInstrument, String>,
}

/// Decodes the files to preview on its own thread, so a big one doesn't stop the screen. Only
/// the last file asked for is answered: the ones asked for before it are skipped.
#[derive(Default)]
pub struct PreviewWorker {
    thread: Option<Thread>,
    asked: u64,
    answered: u64,
}

struct Thread {
    requests: Sender<Request>,
    answers: Receiver<Answer>,
}

impl PreviewWorker {
    pub fn request(&mut self, path: PathBuf, settings: ImportSettings) {
        self.asked += 1;
        let request = Request {
            id: self.asked,
            path,
            settings,
        };
        let thread = self.thread.get_or_insert_with(spawn);
        // the thread only goes away with the worker
        let _ = thread.requests.send(request);
    }

    /// The outcome of the last file asked for, once it's decoded.
    pub fn finished(&mut self) -> Option<Result<OctamedicInstrument, String>> {
        let thread = self.thread.as_ref()?;
        let mut latest = None;
        for answer in thread.answers.try_iter() {
            if answer.id == self.asked {
                self.answered = answer.id;
                latest = Some(answer.outcome);
            }
        }
        return latest;
    }

    /// Whether everything asked for has been answered.
    pub fn is_idle(&self) -> bool {
        return self.answered == self.asked;
    }
}

fn spawn() -> Thread {
    let (requests, incoming) = mpsc::channel::<Request>();
    let (outgoing, answers) = mpsc::channel();
    thread::spawn(move || {
        while let Ok(mut request) = incoming.recv() {
            // what was asked for while the last one decoded is out of date
            while let Ok(newer) = incoming.try_recv() {
                request = newer;
            }
            let answer = Answer {
                id: request.id,
                outcome: decode(&request),
            };
            if outgoing.send(answer).is_err() {
                return;
            }
        }
    });
    return Thread { requests, answers };
}

fn decode(request: &Request) -> Result<OctamedicInstrument, String> {
    let too_big = fs::metadata(&request.path).is_ok_and(|metadata| metadata.len() > MAX_BYTES);
    if too_big {
        return Err("Too big to preview".to_owned());
    }
    let bytes = fs::read(&request.path).map_err(|_| "Can't read file".to_owned())?;
    return preview_bytes(&bytes, request.settings).map_err(|error| error.to_string());
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn temp_file(name: &str, bytes: &[u8]) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("octamedic-preview-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        fs::write(&path, bytes).unwrap();
        return path;
    }

    fn wait_for(worker: &mut PreviewWorker) -> Result<OctamedicInstrument, String> {
        let started = Instant::now();
        loop {
            if let Some(outcome) = worker.finished() {
                return outcome;
            }
            assert!(started.elapsed() < Duration::from_secs(10), "no answer");
            thread::yield_now();
        }
    }

    #[test]
    fn a_file_is_decoded_off_the_caller() {
        let path = temp_file("preview-raw", &[1, 2, 3]);
        let mut worker = PreviewWorker::default();
        assert!(worker.is_idle());
        worker.request(path.clone(), ImportSettings::default());
        assert!(!worker.is_idle());
        let instrument = wait_for(&mut worker).unwrap();
        let _ = fs::remove_file(&path);
        assert_eq!(instrument.sample().unwrap().data, [1, 2, 3]);
        assert!(worker.is_idle());
        assert!(worker.finished().is_none());
    }

    #[test]
    fn only_the_last_file_asked_for_is_answered() {
        let first = temp_file("preview-first", &[1]);
        let second = temp_file("preview-second", &[2]);
        let mut worker = PreviewWorker::default();
        worker.request(first.clone(), ImportSettings::default());
        worker.request(second.clone(), ImportSettings::default());
        let instrument = wait_for(&mut worker).unwrap();
        let _ = (fs::remove_file(&first), fs::remove_file(&second));
        assert_eq!(instrument.sample().unwrap().data, [2]);
        assert!(worker.finished().is_none());
    }

    #[test]
    fn a_file_that_isnt_there_says_so() {
        let mut worker = PreviewWorker::default();
        worker.request(PathBuf::from("/no/such/file"), ImportSettings::default());
        assert_eq!(
            wait_for(&mut worker).err().as_deref(),
            Some("Can't read file")
        );
    }
}
