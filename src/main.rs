//! ktts: Kokoro TTS anywhere. One binary: daemon (tray + engine), popup window, and CLI client.

mod audio;
mod config;
mod engine;
mod ipc;
mod theme;
mod tray;
mod ui;
mod widgets;

use ipc::{request, Request};
use std::io::{IsTerminal, Read};
use std::process::{Command, ExitCode};

const USAGE: &str = "\
ktts — Kokoro TTS anywhere

  ktts speak [TEXT…]        speak TEXT (or stdin when TEXT is absent or '-')
  ktts toggle               speak the selection; again to pause, again to resume
  ktts replay               speak the selection (or the last text) from the start
  ktts stop | pause         stop speech / pause-resume
  ktts popup [--selection]  toggle the popup (pre-filled with the selection)
  ktts status               print engine state as JSON
  ktts daemon               run the tray + engine (auto-started by the other commands)
  ktts quit                 stop the daemon and unload the model";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("daemon") => daemon(),
        Some("popup-window") => ui::run(parse_anchor(&args)),
        Some("speak") => speak_args(&args[1..])
            .and_then(|text| request(&Request::Speak { text, voice: None }))
            .map(drop),
        Some("toggle") => request(&Request::Toggle { text: selection() }).map(drop),
        Some("replay") => request(&Request::Replay { text: selection() }).map(drop),
        Some("stop") => request(&Request::Stop).map(drop),
        Some("pause") => request(&Request::Pause).map(drop),
        Some("popup") => {
            let text = args
                .iter()
                .any(|a| a == "--selection")
                .then(selection)
                .filter(|t| !t.trim().is_empty());
            request(&Request::Popup { text }).map(drop)
        }
        Some("status") => request(&Request::Status).map(|v| println!("{v}")),
        Some("quit") => request(&Request::Quit).map(drop),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ktts: {e}");
            if !std::io::stderr().is_terminal() {
                engine::notify(&e); // started from a hotkey: nobody sees stderr
            }
            ExitCode::FAILURE
        }
    }
}

fn daemon() -> Result<(), String> {
    let sock = ipc::socket_path();
    if std::os::unix::net::UnixStream::connect(&sock).is_ok() {
        return Err("daemon already running".into());
    }
    let _ = std::fs::remove_file(&sock); // stale socket from a crash
    let listener = std::os::unix::net::UnixListener::bind(&sock)
        .map_err(|e| format!("bind {}: {e}", sock.display()))?;
    let engine = engine::Engine::new()?;
    let (popup_tx, popup_rx) = std::sync::mpsc::channel();
    {
        let engine = engine.clone();
        std::thread::spawn(move || ipc::serve(listener, engine, popup_tx));
    }
    {
        let engine = engine.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_secs(30));
            engine.idle_tick();
        });
    }
    tray::run(engine, popup_rx)
}

fn speak_args(rest: &[String]) -> Result<String, String> {
    if rest.is_empty() || rest == ["-"] {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|e| format!("reading stdin: {e}"))?;
        return Ok(text);
    }
    Ok(rest.join(" "))
}

/// Highlighted text (X PRIMARY), falling back to the clipboard.
fn selection() -> String {
    ["primary", "clipboard"]
        .iter()
        .filter_map(|sel| {
            Command::new("xclip")
                .args(["-o", "-selection", sel])
                .output()
                .ok()
        })
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .find(|t| !t.trim().is_empty())
        .unwrap_or_default()
}

fn parse_anchor(args: &[String]) -> Option<(f32, f32)> {
    let i = args.iter().position(|a| a == "--anchor")?;
    let (x, y) = args.get(i + 1)?.split_once(',')?;
    Some((x.parse().ok()?, y.parse().ok()?))
}
