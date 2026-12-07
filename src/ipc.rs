//! Daemon socket: one JSON request line in, one JSON reply line out, per connection.

use crate::config::Config;
use crate::engine::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::time::Duration;

#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    Speak {
        text: String,
        #[serde(default)]
        voice: Option<String>,
    },
    Toggle {
        text: String,
    },
    /// Speak from the start: `text`, or the last spoken text when `text` is empty.
    Replay {
        text: String,
    },
    Stop,
    Pause,
    Warm,
    Status,
    GetConfig,
    SetConfig {
        config: Config,
    },
    /// Toggle the popup window; `text` pre-fills it.
    Popup {
        #[serde(default)]
        text: Option<String>,
    },
    Quit,
}

pub fn socket_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    dir.join("ktts.sock")
}

pub fn serve(listener: UnixListener, engine: Arc<Engine>, popup_tx: mpsc::Sender<()>) {
    for conn in listener.incoming().flatten() {
        let (engine, popup_tx) = (engine.clone(), popup_tx.clone());
        std::thread::spawn(move || {
            if let Err(e) = handle(conn, &engine, &popup_tx) {
                eprintln!("ktts: client: {e}");
            }
        });
    }
}

fn handle(
    conn: UnixStream,
    engine: &Arc<Engine>,
    popup_tx: &mpsc::Sender<()>,
) -> std::io::Result<()> {
    let mut line = String::new();
    BufReader::new(&conn).read_line(&mut line)?;
    let reply = match serde_json::from_str::<Request>(&line) {
        Err(e) => Err(format!("bad request: {e}")),
        Ok(Request::Quit) => {
            writeln!(&conn, "{}", json!({"ok": null}))?;
            engine.shutdown();
            let _ = std::fs::remove_file(socket_path());
            std::process::exit(0);
        }
        Ok(req) => dispatch(req, engine, popup_tx),
    };
    let reply = match reply {
        Ok(v) => json!({ "ok": v }),
        Err(e) => json!({ "err": e }),
    };
    writeln!(&conn, "{reply}")
}

fn dispatch(
    req: Request,
    engine: &Arc<Engine>,
    popup_tx: &mpsc::Sender<()>,
) -> Result<Value, String> {
    Ok(match req {
        Request::Speak { text, voice } => json!(engine.speak(&text, voice.as_deref())?),
        Request::Toggle { text } => json!(engine.toggle(&text)?),
        Request::Replay { text } => json!(engine.replay(&text)?),
        Request::Stop => json!(engine.stop()),
        Request::Pause => json!(engine.pause()),
        Request::Warm => json!(engine.warm()?),
        Request::Status => json!(engine.status()),
        Request::GetConfig => {
            let text = engine
                .popup_text
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .take();
            json!({ "config": engine.config(), "text": text })
        }
        Request::SetConfig { config } => json!(engine.set_config(config)?),
        Request::Popup { text } => {
            *engine.popup_text.lock().unwrap_or_else(|p| p.into_inner()) = text;
            popup_tx.send(()).map_err(|e| e.to_string())?;
            Value::Null
        }
        Request::Quit => unreachable!("handled before dispatch"),
    })
}

/// Send one request; starts the daemon first if it isn't running.
pub fn request(req: &Request) -> Result<Value, String> {
    let conn = match UnixStream::connect(socket_path()) {
        Ok(c) => c,
        Err(_) if matches!(req, Request::Quit) => return Err("daemon is not running".into()),
        Err(_) => start_daemon()?,
    };
    conn.set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(|e| e.to_string())?;
    writeln!(
        &conn,
        "{}",
        serde_json::to_string(req).map_err(|e| e.to_string())?
    )
    .map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(&conn)
        .read_line(&mut line)
        .map_err(|e| format!("daemon did not answer: {e}"))?;
    let mut reply: Value = serde_json::from_str(&line).map_err(|e| format!("bad reply: {e}"))?;
    match reply.get("err").and_then(Value::as_str) {
        Some(e) => Err(e.to_string()),
        None => Ok(reply["ok"].take()),
    }
}

fn start_daemon() -> Result<UnixStream, String> {
    use std::os::unix::process::CommandExt;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let log_dir = crate::config::home().join(".cache");
    let _ = std::fs::create_dir_all(&log_dir);
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_dir.join("ktts.log"))
        .map_err(|e| e.to_string())?;
    std::process::Command::new(exe)
        .arg("daemon")
        .stdin(std::process::Stdio::null())
        .stdout(log.try_clone().map_err(|e| e.to_string())?)
        .stderr(log)
        .process_group(0) // survive the terminal / hotkey that started it
        .spawn()
        .map_err(|e| format!("cannot start daemon: {e}"))?;
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(100));
        if let Ok(c) = UnixStream::connect(socket_path()) {
            return Ok(c);
        }
    }
    Err("daemon did not start, see ~/.cache/ktts.log".into())
}

#[cfg(test)]
mod tests {
    use super::Request;

    #[test]
    fn request_wire_format() {
        let r: Request = serde_json::from_str(r#"{"cmd":"speak","text":"hi"}"#).unwrap();
        assert!(matches!(r, Request::Speak { voice: None, .. }));
        assert_eq!(
            serde_json::to_string(&Request::Stop).unwrap(),
            r#"{"cmd":"stop"}"#
        );
        assert!(serde_json::from_str::<Request>(r#"{"cmd":"nope"}"#).is_err());
    }
}
