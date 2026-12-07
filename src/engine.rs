//! Owns the Python synthesis worker: cold start on demand, streaming, cancel, idle unload.

use crate::audio::Audio;
use crate::config::{self, Config};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

// shortcut: worker path is fixed at build time, rebuild (cargo install) if the repo moves
const WORKER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/worker/ktts_worker.py");

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// "cold" | "warming" | "warm"
    pub state: String,
    /// "CUDA" or "CPU" once warm
    pub provider: String,
    pub speaking: bool,
    pub paused: bool,
    pub level: f32,
    pub error: Option<String>,
}

struct Worker {
    child: Child,
    stdin: ChildStdin,
    generation: u64,
}

struct Inner {
    cfg: Config,
    worker: Option<Worker>,
    generation: u64,
    warm: bool,
    provider: String,
    next_id: u32,
    current: u32,
    /// Current request still has sentences coming from the worker.
    pending: bool,
    rate: f32,
    last_used: Instant,
    error: Option<String>,
    last_stderr: String,
    /// Text of the latest speak request, so the hotkey can tell "resume" from "new selection".
    last_text: String,
}

pub struct Engine {
    inner: Mutex<Inner>,
    audio: Audio,
    pub popup_text: Mutex<Option<String>>,
}

impl Engine {
    pub fn new() -> Result<Arc<Self>, String> {
        let audio = Audio::new()?;
        let cfg = Config::load();
        audio.sink.set_volume(cfg.volume);
        Ok(Arc::new(Self {
            inner: Mutex::new(Inner {
                cfg,
                worker: None,
                generation: 0,
                warm: false,
                provider: String::new(),
                next_id: 0,
                current: 0,
                pending: false,
                rate: 1.0,
                last_used: Instant::now(),
                error: None,
                last_stderr: String::new(),
                last_text: String::new(),
            }),
            audio,
            popup_text: Mutex::new(None),
        }))
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn config(&self) -> Config {
        self.lock().cfg.clone()
    }

    pub fn set_config(&self, mut cfg: Config) -> Result<(), String> {
        let mut g = self.lock();
        cfg.known_voices = g.cfg.known_voices.clone(); // owned by the daemon, not the popup
        self.audio.sink.set_volume(cfg.volume);
        g.cfg = cfg;
        g.cfg.save().map_err(|e| format!("saving config: {e}"))
    }

    pub fn status(&self) -> Status {
        let g = self.lock();
        Status {
            state: match (&g.worker, g.warm) {
                (None, _) => "cold",
                (Some(_), false) => "warming",
                (Some(_), true) => "warm",
            }
            .into(),
            provider: g.provider.clone(),
            speaking: g.pending || !self.audio.sink.empty(),
            paused: self.audio.sink.is_paused(),
            level: self.audio.level(),
            error: g.error.clone(),
        }
    }

    /// Start the worker if it isn't running, so the next speak is fast (popup open = pre-warm).
    pub fn warm(self: &Arc<Self>) -> Result<(), String> {
        let mut g = self.lock();
        g.last_used = Instant::now();
        if g.worker.is_none() {
            self.spawn(&mut g)?;
        }
        Ok(())
    }

    pub fn speak(self: &Arc<Self>, text: &str, voice_override: Option<&str>) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("nothing to speak".into());
        }
        let mut g = self.lock();
        self.cancel(&mut g);
        g.next_id += 1;
        let (id, cfg) = (g.next_id, g.cfg.clone());
        let voice = voice_override.unwrap_or(&cfg.voice);
        let (speed, rate) = config::rates(cfg.speed, cfg.pitch);
        let req = serde_json::json!({
            "op": "speak", "id": id, "text": text,
            "voice": cfg.voice_mix(voice_override), "speed": speed, "lang": config::lang_for(voice),
        });
        (g.current, g.pending, g.rate, g.error, g.last_used) =
            (id, true, rate, None, Instant::now());
        if voice_override.is_none() {
            g.last_text = text.to_string(); // voice samples are not something to resume
        }
        self.send(&mut g, &req)
    }

    pub fn stop(&self) {
        let mut g = self.lock();
        self.cancel(&mut g);
    }

    /// The hotkey: pause what's playing, resume it on the next press, or start `text` if it's new.
    /// Returns true if audio is (or will be) playing afterwards.
    pub fn toggle(self: &Arc<Self>, text: &str) -> Result<bool, String> {
        let s = self.status();
        let same = text.trim().is_empty() || self.lock().last_text == text.trim();
        match toggle_action(s.speaking, s.paused, same) {
            Toggle::Pause => {
                self.audio.sink.pause();
                Ok(false)
            }
            Toggle::Resume => {
                self.audio.sink.play();
                Ok(true)
            }
            Toggle::Start => self.speak(text, None).map(|()| true),
        }
    }

    /// Start over from the first sentence: the selection if there is one, else the last text.
    pub fn replay(self: &Arc<Self>, text: &str) -> Result<(), String> {
        let last = self.lock().last_text.clone();
        let text = replay_text(text, &last).ok_or("nothing to replay: select some text first")?;
        self.speak(&text, None)
    }

    pub fn pause(&self) {
        let sink = &self.audio.sink;
        if sink.is_paused() {
            sink.play()
        } else {
            sink.pause()
        }
    }

    /// Unload the model after `idle_minutes` without speech; frees all GPU memory.
    pub fn idle_tick(&self) {
        let mut g = self.lock();
        let idle = Duration::from_secs(g.cfg.idle_minutes.max(1) * 60);
        if g.worker.is_some()
            && !g.pending
            // paused audio is already generated and queued, so the model can go while you're away
            && (self.audio.sink.empty() || self.audio.sink.is_paused())
            && g.last_used.elapsed() > idle
        {
            eprintln!("ktts: idle for {idle:?}, unloading model");
            Self::kill(&mut g);
        }
    }

    pub fn shutdown(&self) {
        Self::kill(&mut self.lock());
    }

    fn kill(g: &mut Inner) {
        g.warm = false;
        g.pending = false;
        if let Some(mut w) = g.worker.take() {
            let _ = w.child.kill();
            let _ = w.child.wait();
        }
    }

    fn cancel(&self, g: &mut Inner) {
        if g.pending {
            let req = serde_json::json!({"op": "cancel", "id": g.current});
            if let Some(w) = g.worker.as_mut() {
                let _ = writeln!(w.stdin, "{req}");
            }
            g.pending = false;
        }
        self.audio.stop();
    }

    /// Write a request, restarting the worker once if it has died since the last request.
    fn send(self: &Arc<Self>, g: &mut Inner, req: &serde_json::Value) -> Result<(), String> {
        for attempt in 0..2 {
            if g.worker.is_none() {
                self.spawn(g)?;
            }
            let w = g.worker.as_mut().expect("spawned above");
            if writeln!(w.stdin, "{req}")
                .and_then(|()| w.stdin.flush())
                .is_ok()
            {
                return Ok(());
            }
            eprintln!("ktts: worker pipe closed (attempt {attempt}), restarting");
            Self::kill(g);
            g.pending = true; // kill() cleared it; this request is being retried
        }
        g.pending = false;
        Err("speech engine failed to start".into())
    }

    fn spawn(self: &Arc<Self>, g: &mut Inner) -> Result<(), String> {
        let python = config::home().join(".local/share/ktts/venv/bin/python");
        let mut child = Command::new(&python)
            .args(["-I", WORKER])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot start {}: {e} (run install.sh)", python.display()))?;
        g.generation += 1;
        let generation = g.generation;
        let stdout = child.stdout.take().expect("piped");
        let stderr = child.stderr.take().expect("piped");
        let stdin = child.stdin.take().expect("piped");
        g.worker = Some(Worker {
            child,
            stdin,
            generation,
        });
        (g.warm, g.last_stderr) = (false, String::new());

        let me = self.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                eprintln!("worker: {line}");
                me.lock().last_stderr = line;
            }
        });
        let me = self.clone();
        std::thread::spawn(move || {
            let mut r = BufReader::new(stdout);
            while let Ok(Some((tag, id, payload))) = read_frame(&mut r) {
                me.on_frame(generation, tag, id, payload);
            }
            me.on_exit(generation);
        });
        Ok(())
    }

    fn on_frame(&self, generation: u64, tag: u8, id: u32, payload: Vec<u8>) {
        let mut g = self.lock();
        if g.worker.as_ref().map(|w| w.generation) != Some(generation) {
            return; // frame from a worker we already killed
        }
        match tag {
            b'R' => {
                #[derive(Deserialize)]
                struct Ready {
                    provider: String,
                    voices: Vec<String>,
                }
                match serde_json::from_slice::<Ready>(&payload) {
                    Ok(r) => {
                        (g.warm, g.provider) = (true, r.provider);
                        if g.cfg.known_voices != r.voices {
                            g.cfg.known_voices = r.voices;
                            let _ = g.cfg.save();
                        }
                    }
                    Err(e) => eprintln!("ktts: bad ready frame: {e}"),
                }
            }
            b'A' if id == g.current && g.pending => {
                let samples = payload
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| f32::from_le_bytes(*b))
                    .collect();
                self.audio.play(samples, g.rate);
            }
            b'E' if id == g.current => {
                g.pending = false;
                g.last_used = Instant::now();
            }
            b'X' => {
                let msg = String::from_utf8_lossy(&payload).into_owned();
                notify(&format!("Speech failed: {msg}"));
                g.error = Some(msg);
            }
            _ => {}
        }
    }

    fn on_exit(&self, generation: u64) {
        let mut g = self.lock();
        if g.worker.as_ref().map(|w| w.generation) != Some(generation) {
            return; // intentional kill (idle, stop) already cleaned up
        }
        let msg = match g.last_stderr.as_str() {
            "" => "speech engine stopped unexpectedly".to_string(),
            last => format!("speech engine stopped unexpectedly: {last}"),
        };
        eprintln!("ktts: {msg}");
        notify(&msg);
        g.error = Some(msg);
        Self::kill(&mut g);
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Toggle {
    Pause,
    Resume,
    Start,
}

/// Text to replay: a non-empty selection wins, else the last spoken text.
fn replay_text(selection: &str, last: &str) -> Option<String> {
    [selection, last]
        .into_iter()
        .map(str::trim)
        .find(|t| !t.is_empty())
        .map(str::to_string)
}

/// `same`: the selection is empty or is the text already queued.
fn toggle_action(speaking: bool, paused: bool, same: bool) -> Toggle {
    match (speaking, paused) {
        (true, false) => Toggle::Pause,
        (true, true) if same => Toggle::Resume,
        _ => Toggle::Start,
    }
}

/// One worker frame: tag:u8 | id:u32 LE | len:u32 LE | payload. Ok(None) on clean EOF.
pub fn read_frame(r: &mut impl Read) -> std::io::Result<Option<(u8, u32, Vec<u8>)>> {
    let mut head = [0u8; 9];
    match r.read_exact(&mut head) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let id = u32::from_le_bytes(head[1..5].try_into().expect("4 bytes"));
    let len = u32::from_le_bytes(head[5..9].try_into().expect("4 bytes")) as usize;
    let mut payload = vec![0; len];
    r.read_exact(&mut payload)?;
    Ok(Some((head[0], id, payload)))
}

pub fn notify(msg: &str) {
    let _ = Command::new("notify-send")
        .args(["-a", "ktts", "-i", "audio-speakers", "Kokoro TTS", msg])
        .spawn();
}

#[cfg(test)]
mod tests {
    use super::{read_frame, replay_text, toggle_action, Toggle};

    #[test]
    fn replay_prefers_selection_then_last_text() {
        assert_eq!(replay_text(" new ", "old").as_deref(), Some("new"));
        assert_eq!(replay_text("  ", "old").as_deref(), Some("old"));
        assert_eq!(replay_text("", ""), None);
    }

    #[test]
    fn hotkey_pauses_resumes_or_starts() {
        assert_eq!(toggle_action(true, false, true), Toggle::Pause);
        assert_eq!(toggle_action(true, false, false), Toggle::Pause);
        assert_eq!(toggle_action(true, true, true), Toggle::Resume);
        assert_eq!(toggle_action(true, true, false), Toggle::Start); // new selection while paused
        assert_eq!(toggle_action(false, false, true), Toggle::Start); // finished: read again
    }

    fn frame(tag: u8, id: u32, payload: &[u8]) -> Vec<u8> {
        let mut v = vec![tag];
        v.extend(id.to_le_bytes());
        v.extend((payload.len() as u32).to_le_bytes());
        v.extend(payload);
        v
    }

    #[test]
    fn frames_parse_in_sequence() {
        let mut bytes = frame(b'A', 7, &1.5f32.to_le_bytes());
        bytes.extend(frame(b'E', 7, b""));
        let mut r = bytes.as_slice();
        assert_eq!(
            read_frame(&mut r).unwrap(),
            Some((b'A', 7, 1.5f32.to_le_bytes().to_vec()))
        );
        assert_eq!(read_frame(&mut r).unwrap(), Some((b'E', 7, vec![])));
        assert_eq!(read_frame(&mut r).unwrap(), None);
    }

    #[test]
    fn truncated_payload_is_an_error() {
        let bytes = frame(b'X', 1, b"hello");
        assert!(read_frame(&mut &bytes[..bytes.len() - 2]).is_err());
    }
}
