use std::{
    env,
    io::{IsTerminal, stderr},
    path::PathBuf,
    thread,
};

mod commands;

use mmd::mmd::parser::OctamedMMDParser;
use octamedic_util::update;

use crate::commands::{
    repl::{Command, MMDRepl},
    rewrite::RewriteCommand,
};

fn main() {
    let mut args: Vec<String> = env::args().collect();
    let skip_update_check = args.iter().any(|arg| arg == "--no-update-check");
    args.retain(|arg| arg != "--no-update-check");
    if !skip_update_check && stderr().is_terminal() {
        thread::spawn(|| {
            if let Some(release) = update::newer_release(env!("CARGO_PKG_VERSION")) {
                eprintln!("{}", release.announcement());
            }
        });
    }
    let path = PathBuf::from(&args[1]);
    // --rewrite parses and writes it straight back, no repl

    if args.get(2).map(|s| s.as_str()) == Some("--rewrite") {
        println!("Parsing file {}", path.to_string_lossy());
        let mut mmd = match OctamedMMDParser::new().parse_file(&path) {
            Ok(modules) => modules
                .into_iter()
                .next()
                .expect("a parsed file has a module"),
            Err(error) => {
                eprintln!("Couldn't open {}: {error}", path.to_string_lossy());
                std::process::exit(1);
            }
        };
        if let Err(error) = (RewriteCommand {}).run(&mut mmd) {
            eprintln!("Couldn't rewrite it: {error:?}");
            std::process::exit(1);
        }
        println!("Done.");
        return;
    }
    println!("Opening module: {}", path.to_string_lossy());
    MMDRepl::start(path);
}
