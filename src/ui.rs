//! The popup: a borderless Signal Matte card that talks to the daemon over the socket.

use crate::config::{self, Config};
use crate::engine::Status;
use crate::ipc::{request, Request};
use crate::theme::{self, kicker, mono, sans, space, CARD_RADIUS, P, RADIUS};
use crate::widgets::{self, Icon};
use eframe::egui::{
    self, vec2, Align, Frame, Key, Layout, Margin, RichText, Rounding, Sense, Stroke, TextEdit, Ui,
};
use std::ops::RangeInclusive;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

pub const POPUP_W: f32 = 384.0;
/// Card height with Blend off; the blend mix row adds `BLEND_ROW_H`.
const POPUP_H: f32 = 544.0;
const BLEND_ROW_H: f32 = 34.0;

const ROW_H: f32 = 26.0;
/// Text area height: five lines of 14 pt Plus Jakarta Sans.
const TEXT_H: f32 = 96.0;
const LABEL_W: f32 = 58.0;
const VALUE_W: f32 = 64.0;
const METER_CELLS: usize = 26;
const POLL: Duration = Duration::from_millis(80);

pub fn run(anchor: Option<(f32, f32)>) -> Result<(), String> {
    let viewport = egui::ViewportBuilder::default()
        .with_app_id("ktts")
        .with_title("ktts")
        .with_inner_size([POPUP_W, POPUP_H])
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_always_on_top()
        .with_window_type(egui::X11WindowType::Utility);
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "ktts",
        options,
        Box::new(move |cc| Ok(Box::new(Popup::new(&cc.egui_ctx, anchor)))),
    )
    .map_err(|e| e.to_string())
}

enum Reply {
    Status(Status),
    Voices(Vec<String>),
    Error(String),
}

/// Runs daemon requests off the UI thread so a slow socket never stalls a frame.
/// Sends requests in order, polls status every `POLL`, and repaints only when something changed.
fn spawn_link(ctx: egui::Context) -> (Sender<Request>, Receiver<Reply>) {
    let (req_tx, req_rx) = mpsc::channel::<Request>();
    let (rep_tx, rep_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let send = |r: Reply| {
            let alive = rep_tx.send(r).is_ok();
            ctx.request_repaint();
            alive
        };
        let (mut last, mut have_voices) = (None::<Status>, false);
        loop {
            match req_rx.recv_timeout(POLL) {
                Ok(req) => {
                    if let Err(e) = request(&req) {
                        if !send(Reply::Error(e)) {
                            return;
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return, // popup closed
            }
            let status = request(&Request::Status)
                .and_then(|v| serde_json::from_value::<Status>(v).map_err(|e| e.to_string()));
            let alive = match status {
                Ok(s) if last.as_ref() == Some(&s) => true,
                Ok(s) => {
                    let warm = s.state == "warm";
                    last = Some(s.clone());
                    let mut alive = send(Reply::Status(s));
                    if warm && !have_voices {
                        have_voices = true;
                        if let Ok(v) = request(&Request::GetConfig) {
                            let voices =
                                serde_json::from_value(v["config"]["known_voices"].clone())
                                    .unwrap_or_default();
                            alive &= send(Reply::Voices(voices));
                        }
                    }
                    alive
                }
                Err(e) => send(Reply::Error(e)),
            };
            if !alive {
                return;
            }
        }
    });
    (req_tx, rep_rx)
}

struct Popup {
    text: String,
    chars: usize,
    cfg: Config,
    /// Last config sent to the daemon, to send only real changes.
    sent: Config,
    status: Status,
    error: Option<String>,
    focus_text: bool,
    /// Drawn on the next frame's text frame border (the frame is painted before the editor reports focus).
    text_focused: bool,
    /// Top-right corner in physical pixels; applied on the first frame once the scale is known.
    anchor: Option<(f32, f32)>,
    /// Blend state the window was last sized for (None until the first frame).
    sized_for_blend: Option<bool>,
    tx: Sender<Request>,
    rx: Receiver<Reply>,
}

impl Popup {
    fn new(ctx: &egui::Context, anchor: Option<(f32, f32)>) -> Self {
        theme::apply(ctx);
        // One blocking read before the first frame: the window should open with real settings.
        let (cfg, text, error) = match request(&Request::GetConfig) {
            Ok(v) => (
                serde_json::from_value(v["config"].clone()).unwrap_or_default(),
                v["text"].as_str().unwrap_or_default().to_string(),
                None,
            ),
            Err(e) => (Config::default(), String::new(), Some(e)),
        };
        let (tx, rx) = spawn_link(ctx.clone());
        let mut popup = Self {
            chars: text.chars().count(),
            text,
            sent: cfg.clone(),
            cfg,
            status: Status::default(),
            error,
            focus_text: true,
            text_focused: false,
            anchor,
            sized_for_blend: None,
            tx,
            rx,
        };
        popup.send(Request::Warm); // pre-warm: by the time you've typed, the model is loaded
        popup
    }

    fn send(&mut self, req: Request) {
        if self.tx.send(req).is_err() {
            self.error = Some("lost connection to the ktts daemon".into());
        }
    }

    fn push_config(&mut self) {
        if self.cfg != self.sent {
            self.sent = self.cfg.clone();
            self.send(Request::SetConfig {
                config: self.cfg.clone(),
            });
        }
    }

    fn speak(&mut self, voice: Option<String>, text: String) {
        self.push_config();
        self.error = None;
        self.send(Request::Speak { text, voice });
    }

    fn drain(&mut self) {
        while let Ok(reply) = self.rx.try_recv() {
            match reply {
                Reply::Status(s) => self.status = s,
                Reply::Voices(v) => {
                    self.sent.known_voices.clone_from(&v);
                    self.cfg.known_voices = v;
                }
                Reply::Error(e) => self.error = Some(e),
            }
        }
    }
}

impl eframe::App for Popup {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4] // transparent corners around the rounded card
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some((right, top)) = self.anchor.take() {
            let ppp = ctx.pixels_per_point();
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
                right / ppp - POPUP_W,
                top / ppp,
            )));
        }
        self.drain();
        if self.sized_for_blend != Some(self.cfg.blend_enabled) {
            self.sized_for_blend = Some(self.cfg.blend_enabled);
            let h = popup_height(self.cfg.blend_enabled);
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(POPUP_W, h)));
        }
        // No close-on-focus-loss: with xmonad's focusFollowsMouse, merely hovering another window steals focus.
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            close(ctx);
        }
        let ctrl_enter = ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::Enter));

        egui::CentralPanel::default()
            .frame(Frame::none())
            .show(ctx, |ui| {
                Frame::none()
                    .fill(P.bg)
                    .stroke(Stroke::new(1.0_f32, P.border))
                    .rounding(Rounding::same(CARD_RADIUS))
                    .inner_margin(Margin::same(space::MD))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.set_height(ui.available_height());
                        self.header(ui);
                        ui.add_space(space::MD);
                        self.text_box(ui);
                        ui.add_space(space::MD);
                        self.voice_rows(ui);
                        self.sliders(ui);
                        ui.add_space(space::SM);
                        self.meter(ui);
                        ui.add_space(space::MD);
                        self.transport(ui, ctrl_enter);
                        self.footer(ui);
                    });
            });

        if !ctx.input(|i| i.pointer.any_down()) {
            self.push_config(); // after a slider drag ends, not on every frame of it
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // The link thread dies with the window, so the last change is saved directly.
        if self.cfg != self.sent {
            if let Err(e) = request(&Request::SetConfig {
                config: self.cfg.clone(),
            }) {
                eprintln!("ktts: saving settings on close: {e}");
            }
        }
    }
}

impl Popup {
    fn header(&self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let (mark, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
            ui.painter().rect_filled(mark, 9.0, P.accent);
            widgets::paint_icon(ui.painter(), mark.center(), Icon::Wave, P.on_accent, 1.1);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.spacing_mut().interact_size.y = 14.0; // status row is text height, not a control's
                ui.label(RichText::new("kokoro.").font(sans(700, 18.0)).color(P.fg));
                let (tone, text) = badge(&self.status);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let (dot, _) = ui.allocate_exact_size(vec2(7.0, 12.0), Sense::hover());
                    let color = match tone {
                        Tone::Idle => P.muted,
                        Tone::Busy => P.yellow,
                        Tone::Ready => P.green,
                        Tone::Live => {
                            // gentle pulse while speaking; frames come from the meter's repaints
                            let t = (ui.input(|i| i.time) * 4.0).sin() as f32 * 0.5 + 0.5;
                            widgets::lerp(P.accent.gamma_multiply(0.55), P.accent, t)
                        }
                    };
                    ui.painter().circle_filled(dot.center(), 3.5, color);
                    ui.label(kicker(&text, P.muted));
                });
            });
            // push the close button to the right edge without a nested layout (those take full height)
            ui.add_space((ui.available_width() - 24.0).max(0.0));
            if widgets::ghost_icon(ui, Icon::Close, "Close (Esc)").clicked() {
                close(ui.ctx());
            }
        });
    }

    fn text_box(&mut self, ui: &mut Ui) {
        // Painted, not nested layouts: a right-aligned child layout would stretch the row's height.
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
        let p = ui.painter();
        let left = p.layout_job(kicker("Text", P.muted));
        p.galley(row.left_top(), left, P.muted);
        let right = p.layout_job(kicker(&format!("{} chars", self.chars), P.muted));
        p.galley(
            egui::pos2(row.right() - right.size().x, row.top()),
            right,
            P.muted,
        );
        ui.add_space(space::XS);
        let hint = RichText::new("Type or paste text, or select text anywhere and press Super+S")
            .color(P.muted);
        // Own frame around a fixed-height scroll area: long text scrolls instead of growing the card.
        let border = if self.text_focused {
            P.accent
        } else {
            P.border
        };
        let r = Frame::none()
            .fill(P.surface)
            .stroke(Stroke::new(1.0_f32, border))
            .rounding(Rounding::same(RADIUS))
            .inner_margin(Margin::symmetric(10.0, 8.0))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("text")
                    .min_scrolled_height(TEXT_H)
                    .max_height(TEXT_H)
                    .show(ui, |ui| {
                        ui.add_sized(
                            vec2(ui.available_width(), TEXT_H),
                            TextEdit::multiline(&mut self.text)
                                .hint_text(hint)
                                .frame(false)
                                .margin(Margin::ZERO)
                                .font(sans(400, 14.0)),
                        )
                    })
                    .inner
            })
            .inner;
        self.text_focused = r.has_focus();
        if r.changed() {
            self.chars = self.text.chars().count();
        }
        if self.focus_text {
            r.request_focus();
            self.focus_text = false;
        }
    }

    fn voice_rows(&mut self, ui: &mut Ui) {
        let mut voices = self.cfg.known_voices.clone();
        for v in [&self.cfg.voice, &self.cfg.blend_voice] {
            if !voices.contains(v) {
                voices.push(v.clone());
            }
        }
        let mut sample = None;
        ui.horizontal(|ui| {
            row_label(ui, "Voice");
            let w = ui.available_width() - ROW_H - space::SM;
            voice_combo(ui, "voice", &mut self.cfg.voice, &voices, w);
            let tip = format!("Hear {}", config::pretty_name(&self.cfg.voice));
            if widgets::icon_button(ui, Icon::Play, ROW_H, true, &tip).clicked() {
                sample = Some(self.cfg.voice.clone());
            }
        });
        ui.horizontal(|ui| {
            row_label(ui, "Blend");
            widgets::switch(ui, &mut self.cfg.blend_enabled, "Mix in a second voice");
            let on = self.cfg.blend_enabled;
            let w = ui.available_width() - ROW_H - space::SM;
            ui.add_enabled_ui(on, |ui| {
                voice_combo(ui, "blend", &mut self.cfg.blend_voice, &voices, w)
            });
            let tip = if on {
                format!("Hear {}", config::pretty_name(&self.cfg.blend_voice))
            } else {
                "Turn on Blend first".into()
            };
            if widgets::icon_button(ui, Icon::Play, ROW_H, on, &tip).clicked() {
                sample = Some(self.cfg.blend_voice.clone());
            }
        });
        if self.cfg.blend_enabled {
            let (a, b) = (
                config::pretty_name(&self.cfg.voice),
                config::pretty_name(&self.cfg.blend_voice),
            );
            let mut pct = self.cfg.blend_mix * 100.0;
            let shown = blend_value(pct);
            let r = slider_row(ui, "", &mut pct, 0.0..=100.0, 1.0, &shown);
            reset_tip(r, &mut pct, 30.0, &format!("{a} / {b} mix"));
            self.cfg.blend_mix = (pct / 100.0).clamp(0.0, 1.0);
        }
        if let Some(v) = sample {
            self.speak(Some(v.clone()), config::sample_text(&v).to_string());
        }
    }

    fn sliders(&mut self, ui: &mut Ui) {
        let c = &mut self.cfg;
        let shown = fmt_speed(c.speed);
        let r = slider_row(ui, "Speed", &mut c.speed, 0.5..=2.0, 0.05, &shown);
        reset_tip(r, &mut c.speed, 1.0, "Speaking rate");
        let shown = fmt_pitch(c.pitch);
        let r = slider_row(ui, "Pitch", &mut c.pitch, -6.0..=6.0, 0.5, &shown);
        reset_tip(r, &mut c.pitch, 0.0, "Semitones up or down");
        let mut pct = c.volume * 100.0;
        let shown = format!("{pct:.0}%");
        let r = slider_row(ui, "Volume", &mut pct, 0.0..=100.0, 1.0, &shown);
        reset_tip(r, &mut pct, 80.0, "Playback volume");
        c.volume = pct / 100.0;
    }

    fn meter(&self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            row_label(ui, "Output");
            let target = if self.status.speaking && !self.status.paused {
                meter_cells(self.status.level)
            } else {
                0.0
            };
            let lit = ui
                .ctx()
                .animate_value_with_time(egui::Id::new("meter"), target, 0.08);
            widgets::segment_meter(ui, METER_CELLS, lit, ui.available_width());
        });
    }

    fn transport(&mut self, ui: &mut Ui, ctrl_enter: bool) {
        let has_text = !self.text.trim().is_empty();
        let speaking = self.status.speaking;
        ui.horizontal(|ui| {
            let w = ui.available_width() - 2.0 * (34.0 + space::SM);
            let tip = if has_text {
                "Speak the text (Ctrl+Enter)"
            } else {
                "Type or paste some text first"
            };
            if widgets::primary_button(ui, Icon::Play, "Speak", w, has_text, tip).clicked()
                || (ctrl_enter && has_text)
            {
                self.speak(None, self.text.clone());
            }
            let (icon, tip) = if self.status.paused {
                (Icon::Play, "Resume")
            } else {
                (Icon::Pause, "Pause")
            };
            if widgets::icon_button(
                ui,
                icon,
                34.0,
                speaking,
                if speaking { tip } else { "Nothing is playing" },
            )
            .clicked()
            {
                self.send(Request::Pause);
            }
            if widgets::icon_button(
                ui,
                Icon::Stop,
                34.0,
                speaking,
                if speaking {
                    "Stop"
                } else {
                    "Nothing is playing"
                },
            )
            .clicked()
            {
                self.send(Request::Stop);
            }
        });
    }

    fn footer(&self, ui: &mut Ui) {
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            match self.error.as_ref().or(self.status.error.as_ref()) {
                Some(e) => {
                    ui.label(RichText::new(e).font(sans(400, 12.5)).color(P.red));
                }
                None => {
                    ui.label(kicker("Ctrl+Enter speak · Esc close", P.muted));
                }
            }
        });
    }
}

fn close(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
}

/// Fixed-width left lane holding a kicker label, so every row's control starts at the same x.
fn row_label(ui: &mut Ui, text: &str) {
    ui.allocate_ui_with_layout(
        vec2(LABEL_W, ROW_H),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_size(vec2(LABEL_W, ROW_H));
            ui.label(kicker(text, P.muted));
        },
    );
}

/// Label lane, slider, right-aligned mono value lane. Returns the slider's response.
fn slider_row(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
    step: f64,
    shown: &str,
) -> egui::Response {
    ui.horizontal(|ui| {
        row_label(ui, label);
        ui.spacing_mut().slider_width = ui.available_width() - VALUE_W - space::SM;
        // Handle radius is height / 2.5; the stroke draws a white ring (orange while dragged)
        // because its fill slot is shared with the rail.
        ui.spacing_mut().interact_size.y = 17.0;
        let w = &mut ui.visuals_mut().widgets;
        w.inactive.fg_stroke = Stroke::new(2.5_f32, P.fg);
        w.hovered.fg_stroke = Stroke::new(2.5_f32, P.fg);
        w.hovered.expansion = 1.0;
        w.active.fg_stroke = Stroke::new(2.5_f32, P.accent);
        w.active.expansion = 1.0;
        let r = ui.add(
            egui::Slider::new(value, range)
                .step_by(step)
                .show_value(false),
        );
        ui.allocate_ui_with_layout(
            vec2(VALUE_W, ROW_H),
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.label(RichText::new(shown).font(mono(12.0)).color(P.secondary));
            },
        );
        r
    })
    .inner
}

/// Double-click a slider to put it back to `default`; the tooltip says so.
fn reset_tip(r: egui::Response, value: &mut f32, default: f32, tip: &str) {
    if r.double_clicked() {
        *value = default;
    }
    r.on_hover_text(format!("{tip} · double-click to reset"));
}

/// Voice dropdown: name plus a muted region/gender tag, grouped by language and gender.
fn voice_combo(ui: &mut Ui, id: &str, selected: &mut String, voices: &[String], width: f32) {
    let mut shown = egui::text::LayoutJob::default();
    shown.append(
        &config::pretty_name(selected),
        0.0,
        egui::TextFormat::simple(sans(400, 13.5), P.fg),
    );
    shown.append(
        &config::short_tag(selected),
        8.0,
        egui::TextFormat::simple(mono(10.5), P.muted),
    );
    egui::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .width(width)
        .height(320.0)
        .show_ui(ui, |ui| {
            // selected row: dark text on accent (white on orange fails contrast)
            ui.visuals_mut().override_text_color = None;
            ui.visuals_mut().selection.stroke.color = P.on_accent;
            let mut group = String::new();
            for v in voices {
                let g = config::group_label(v);
                if g != group {
                    ui.add_space(space::XS);
                    ui.label(kicker(&g, P.muted));
                    group = g;
                }
                ui.push_id(v, |ui| {
                    ui.selectable_value(selected, v.clone(), config::pretty_name(v))
                });
            }
        });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    Idle,
    Busy,
    Ready,
    Live,
}

/// Status line under the wordmark, e.g. (Ready, "GPU · ready").
fn badge(s: &Status) -> (Tone, String) {
    let engine = match s.provider.as_str() {
        "CUDA" => "GPU",
        "" => "engine",
        other => other,
    };
    match s.state.as_str() {
        "warm" if s.speaking && s.paused => (Tone::Busy, format!("{engine} · paused")),
        "warm" if s.speaking => (Tone::Live, format!("{engine} · speaking")),
        "warm" => (Tone::Ready, format!("{engine} · ready")),
        "warming" => (Tone::Busy, "loading model…".into()),
        _ => (Tone::Idle, "cold · loads on first use".into()),
    }
}

/// Speech RMS sits around 0.02..0.2; the square root spreads it over the meter's cells.
fn meter_cells(level: f32) -> f32 {
    (level.max(0.0) * 6.0).sqrt().min(1.0) * METER_CELLS as f32
}

fn popup_height(blend: bool) -> f32 {
    if blend {
        POPUP_H + BLEND_ROW_H
    } else {
        POPUP_H
    }
}

fn fmt_speed(v: f32) -> String {
    format!("{v:.2}×")
}

fn fmt_pitch(v: f32) -> String {
    format!("{v:+.1} st")
}

fn blend_value(pct: f32) -> String {
    format!("{:.0} / {:.0}", 100.0 - pct, pct)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(state: &str, provider: &str, speaking: bool, paused: bool) -> Status {
        Status {
            state: state.into(),
            provider: provider.into(),
            speaking,
            paused,
            ..Status::default()
        }
    }

    #[test]
    fn badge_covers_every_engine_state() {
        assert_eq!(badge(&status("cold", "", false, false)).0, Tone::Idle);
        assert_eq!(
            badge(&status("warming", "", true, false)),
            (Tone::Busy, "loading model…".into())
        );
        assert_eq!(
            badge(&status("warm", "CUDA", false, false)),
            (Tone::Ready, "GPU · ready".into())
        );
        assert_eq!(
            badge(&status("warm", "CPU", true, false)),
            (Tone::Live, "CPU · speaking".into())
        );
        assert_eq!(badge(&status("warm", "CUDA", true, true)).0, Tone::Busy);
    }

    #[test]
    fn value_formats() {
        assert_eq!(fmt_speed(1.0), "1.00×");
        assert_eq!(fmt_pitch(0.0), "+0.0 st");
        assert_eq!(fmt_pitch(-2.5), "-2.5 st");
        assert_eq!(blend_value(30.0), "70 / 30");
        assert_eq!(popup_height(true) - popup_height(false), BLEND_ROW_H);
    }

    #[test]
    fn meter_is_bounded() {
        assert_eq!(meter_cells(0.0), 0.0);
        assert_eq!(meter_cells(-1.0), 0.0);
        assert_eq!(meter_cells(5.0), METER_CELLS as f32);
        assert!(meter_cells(0.05) > 0.0);
    }
}
