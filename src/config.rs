//! User settings (~/.config/ktts/config.json) and Kokoro voice-name metadata.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    pub voice: String,
    pub blend_enabled: bool,
    pub blend_voice: String,
    /// Share of `blend_voice` in the mix, 0.0..=1.0.
    pub blend_mix: f32,
    /// 0.5..=2.0
    pub speed: f32,
    /// Semitones, -6..=6
    pub pitch: f32,
    /// 0.0..=1.0
    pub volume: f32,
    pub idle_minutes: u64,
    /// Voices reported by the worker last time it loaded, so the popup has a list while cold.
    pub known_voices: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            voice: "af_heart".into(),
            blend_enabled: false,
            blend_voice: "am_adam".into(),
            blend_mix: 0.3,
            speed: 1.0,
            pitch: 0.0,
            volume: 0.8,
            idle_minutes: 15,
            known_voices: Vec::new(),
        }
    }
}

impl Config {
    pub fn path() -> PathBuf {
        home().join(".config/ktts/config.json")
    }

    pub fn load() -> Self {
        let Ok(text) = std::fs::read_to_string(Self::path()) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_else(|e| {
            eprintln!("ktts: ignoring bad {}: {e}", Self::path().display());
            Self::default()
        })
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::path();
        std::fs::create_dir_all(path.parent().expect("config path has a parent"))?;
        std::fs::write(path, serde_json::to_string_pretty(self)?)
    }

    /// Voice mix sent to the worker; `voice_override` (sample button) bypasses blending.
    pub fn voice_mix(&self, voice_override: Option<&str>) -> Vec<(String, f32)> {
        match voice_override {
            Some(v) => vec![(v.to_string(), 1.0)],
            None if self.blend_enabled && self.blend_mix > 0.0 => vec![
                (self.voice.clone(), 1.0 - self.blend_mix),
                (self.blend_voice.clone(), self.blend_mix),
            ],
            None => vec![(self.voice.clone(), 1.0)],
        }
    }
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| "/tmp".into())
}

/// Kokoro speed and playback rate for a wanted tempo and pitch shift.
/// Playing audio at rate r raises pitch and tempo by r, so the model is asked for tempo/r.
// shortcut: pitch range limited by kokoro's 0.5..=2.0 speed bounds, upgrade to a phase vocoder if ±6 st isn't enough
pub fn rates(speed: f32, semitones: f32) -> (f32, f32) {
    let rate = 2f32.powf(semitones / 12.0);
    ((speed / rate).clamp(0.5, 2.0), rate)
}

/// espeak language code from the voice prefix (a=US, b=UK, …).
pub fn lang_for(voice: &str) -> &'static str {
    match voice.as_bytes().first() {
        Some(b'b') => "en-gb",
        Some(b'e') => "es",
        Some(b'f') => "fr-fr",
        Some(b'h') => "hi",
        Some(b'i') => "it",
        Some(b'j') => "ja",
        Some(b'p') => "pt-br",
        Some(b'z') => "cmn",
        _ => "en-us",
    }
}

/// (language, short region tag) from the voice prefix.
fn language(voice: &str) -> (&'static str, &'static str) {
    match voice.as_bytes().first() {
        Some(b'a') => ("American English", "US"),
        Some(b'b') => ("British English", "UK"),
        Some(b'e') => ("Spanish", "ES"),
        Some(b'f') => ("French", "FR"),
        Some(b'h') => ("Hindi", "HI"),
        Some(b'i') => ("Italian", "IT"),
        Some(b'j') => ("Japanese", "JA"),
        Some(b'p') => ("Portuguese", "PT"),
        Some(b'z') => ("Mandarin", "ZH"),
        _ => ("Other", "--"),
    }
}

fn gender(voice: &str) -> Option<&'static str> {
    match voice.as_bytes().get(1) {
        Some(b'f') => Some("female"),
        Some(b'm') => Some("male"),
        _ => None,
    }
}

/// Group heading for the voice picker, e.g. "American English · female".
pub fn group_label(voice: &str) -> String {
    let (lang, _) = language(voice);
    gender(voice).map_or_else(|| lang.to_string(), |g| format!("{lang} · {g}"))
}

/// Compact tag beside a selected voice, e.g. "US · F".
pub fn short_tag(voice: &str) -> String {
    let (_, tag) = language(voice);
    gender(voice).map_or_else(
        || tag.to_string(),
        |g| format!("{tag} · {}", g[..1].to_uppercase()),
    )
}

/// "af_heart" -> "Heart"
pub fn pretty_name(voice: &str) -> String {
    let name = voice.split_once('_').map_or(voice, |(_, n)| n);
    let mut c = name.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// A short line in the voice's own language for the ▶ sample button.
pub fn sample_text(voice: &str) -> &'static str {
    match lang_for(voice) {
        "es" => "Hola, así es como sueno.",
        "fr-fr" => "Bonjour, voici ma voix.",
        "hi" => "नमस्ते, यह मेरी आवाज़ है।",
        "it" => "Ciao, questa è la mia voce.",
        "ja" => "こんにちは、これが私の声です。",
        "pt-br" => "Olá, esta é a minha voz.",
        "cmn" => "你好，这是我的声音。",
        _ => "Hi there, this is how I sound.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_keep_tempo_and_clamp() {
        let (k, r) = rates(1.0, 12.0);
        assert!((r - 2.0).abs() < 1e-5 && (k - 0.5).abs() < 1e-5);
        let (k, r) = rates(1.2, 0.0);
        assert!((r - 1.0).abs() < 1e-6 && (k - 1.2).abs() < 1e-6);
        assert_eq!(rates(0.5, 6.0).0, 0.5); // 0.5/1.41 clamped up
        assert_eq!(rates(2.0, -6.0).0, 2.0); // 2.0*1.41 clamped down
    }

    #[test]
    fn voice_metadata() {
        assert_eq!(lang_for("bf_emma"), "en-gb");
        assert_eq!(lang_for("zm_yunxi"), "cmn");
        assert_eq!(lang_for("??"), "en-us");
        assert_eq!(group_label("am_adam"), "American English · male");
        assert_eq!(short_tag("bf_emma"), "UK · F");
        assert_eq!(short_tag("x"), "--");
        assert_eq!(pretty_name("af_heart"), "Heart");
        assert_eq!(pretty_name("plain"), "Plain");
    }

    #[test]
    fn voice_mix_and_roundtrip() {
        let mut c = Config::default();
        assert_eq!(c.voice_mix(None), vec![("af_heart".into(), 1.0)]);
        c.blend_enabled = true;
        let mix = c.voice_mix(None);
        assert_eq!(mix.len(), 2);
        assert!((mix[0].1 + mix[1].1 - 1.0).abs() < 1e-6);
        assert_eq!(
            c.voice_mix(Some("bm_george")),
            vec![("bm_george".into(), 1.0)]
        );
        let back: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back, c);
        // missing fields fall back to defaults
        let partial: Config = serde_json::from_str(r#"{"speed":1.5}"#).unwrap();
        assert_eq!(partial.voice, "af_heart");
        assert_eq!(partial.speed, 1.5);
    }
}
