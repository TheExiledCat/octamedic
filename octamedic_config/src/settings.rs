use toml::Value;

use crate::{
    CHANNELS, GraphicsBackend, INPUT_GAIN_RANGE, MAX_OFFSET_MS, PREVIEW_GAIN_RANGE,
    VIDEO_STANDARDS, channel_name, video_name,
};

pub const NO_DESCRIPTION: &str = "No description yet.";

/// How a setting is changed when a plain box for its type won't do.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingEditor {
    /// One of these, written as text.
    Choices(Vec<String>),
    /// A number from `low` to `high`.
    Range {
        low: f32,
        high: f32,
    },
    AudioInput,
    AudioOutput,
    MidiInput,
    MidiOutput,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingDescription {
    pub text: &'static str,
    /// Left out for a setting that a box for its value type can change.
    pub editor: Option<SettingEditor>,
}

/// What a setting does and how it's changed, by its key as it is in `config.toml`: `graphics`, or
/// `output.preview_gain` for a key in a section. A key that isn't here gets `NO_DESCRIPTION`.
pub fn describe_setting(key: &str) -> SettingDescription {
    let (text, editor) = match key {
        "video" => (
            "PAL is 50 Hz and NTSC is 60 Hz. It sets the speed songs play at.",
            Some(SettingEditor::Choices(
                VIDEO_STANDARDS.map(video_name).map(str::to_owned).to_vec(),
            )),
        ),
        "graphics" => (
            "Software works on any computer. Use it if OctaMEDIC won't open. Auto picks for you.",
            Some(SettingEditor::Choices(
                GraphicsBackend::for_os(std::env::consts::OS)
                    .into_iter()
                    .map(|backend| backend.name().to_owned())
                    .collect(),
            )),
        ),
        "profiler" => (
            "Records how smoothly OctaMEDIC runs and saves it to profile.txt when you quit. It uses almost no CPU time. Turn it off if you don't need it.",
            None,
        ),
        "fullscreen" => (
            "Starts OctaMEDIC filling the screen, switching the monitor to a low resolution if it can. Alt+Enter turns it on and off while it runs.",
            None,
        ),
        "input.device" => (
            "The microphone or line-in you sample from.",
            Some(SettingEditor::AudioInput),
        ),
        "input.channel" => (
            "Which side of the input to record: left, right or both mixed.",
            Some(SettingEditor::Choices(
                CHANNELS.map(channel_name).map(str::to_owned).to_vec(),
            )),
        ),
        "input.hear" => (
            "Plays the input through the speakers while you sample.",
            None,
        ),
        "input.gain" => (
            "Makes the input louder (above 0) or quieter (below 0), in decibels.",
            Some(range(INPUT_GAIN_RANGE)),
        ),
        "output.device" => (
            "The speakers or sound card OctaMEDIC plays through.",
            Some(SettingEditor::AudioOutput),
        ),
        "output.mono" => (
            "Plays the left and right sides mixed together, like a mono speaker.",
            None,
        ),
        "output.preview_gain" => (
            "How loud sample previews are, in decibels. 0 is the loudest, lower is quieter.",
            Some(range(PREVIEW_GAIN_RANGE)),
        ),
        "midi.offset_ms" => (
            "Delays the MIDI after the sound, or sends it earlier when negative.",
            Some(range([-(MAX_OFFSET_MS as f32), MAX_OFFSET_MS as f32])),
        ),
        "midi.input" => (
            "The keyboard or controller you play notes with.",
            Some(SettingEditor::MidiInput),
        ),
        "midi.output" => (
            "The synth or device that OctaMEDIC sends notes to.",
            Some(SettingEditor::MidiOutput),
        ),
        _ => (NO_DESCRIPTION, None),
    };
    return SettingDescription { text, editor };
}

fn range([low, high]: [f32; 2]) -> SettingEditor {
    return SettingEditor::Range { low, high };
}

/// The settings `Config` leaves out of the file while they have no value, so writing a `Config`
/// doesn't list them, and what each one is then. Keep them in the order `Config` declares them.
pub fn unset_settings() -> Vec<(&'static str, Option<Value>)> {
    return vec![
        ("input.device", None),
        ("output.device", None),
        ("midi.offset_ms", Some(Value::Integer(0))),
        ("midi.input", None),
        ("midi.output", None),
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setting_without_an_arm_gets_the_fallback() {
        let description = describe_setting("theme");
        assert_eq!(description.text, NO_DESCRIPTION);
        assert_eq!(description.editor, None);
    }

    #[test]
    fn choices_come_from_the_values_the_file_accepts() {
        let channels = describe_setting("input.channel").editor;
        assert_eq!(
            channels,
            Some(SettingEditor::Choices(vec![
                "mixed".into(),
                "left".into(),
                "right".into()
            ]))
        );
        let video = describe_setting("video").editor;
        assert_eq!(
            video,
            Some(SettingEditor::Choices(vec!["pal".into(), "ntsc".into()]))
        );
    }

    #[test]
    fn the_ranges_are_the_apps_limits() {
        let range = |key| describe_setting(key).editor;
        assert_eq!(
            range("output.preview_gain"),
            Some(SettingEditor::Range {
                low: -40.0,
                high: 0.0
            })
        );
        assert_eq!(
            range("input.gain"),
            Some(SettingEditor::Range {
                low: -20.0,
                high: 30.0
            })
        );
        assert_eq!(
            range("midi.offset_ms"),
            Some(SettingEditor::Range {
                low: -200.0,
                high: 200.0
            })
        );
    }
}
