//! XEmbed tray icon (GtkStatusIcon; polybar's tray doesn't speak SNI) and popup process control.

use crate::engine::Engine;
use gtk::gdk_pixbuf::{Colorspace, Pixbuf};
use gtk::glib::{self, prelude::*};
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::process::{Child, Command};
use std::rc::Rc;
use std::sync::{mpsc, Arc};
use std::time::Duration;

/// Blocks on the GTK main loop. `popup_rx` receives popup toggles from the socket.
pub fn run(engine: Arc<Engine>, popup_rx: mpsc::Receiver<()>) -> Result<(), String> {
    gtk::init().map_err(|e| format!("gtk init: {e}"))?;
    // gtk-rs dropped its StatusIcon wrapper; register the deprecated-but-working type and drive it via GObject.
    // SAFETY: plain type-registration call with no arguments, made after gtk::init on the GTK thread.
    let ty: glib::Type =
        unsafe { glib::translate::from_glib(gtk::ffi::gtk_status_icon_get_type()) };
    let icon = glib::Object::with_type(ty);
    icon.set_property("tooltip-text", "Kokoro TTS");
    icon.set_property("title", "ktts");
    icon.set_property("pixbuf", dot([0x7a, 0x7f, 0x8a], 0.0));

    let popup: Rc<RefCell<Option<Child>>> = Rc::default();
    {
        let popup = popup.clone();
        icon.connect_local("activate", false, move |_| {
            toggle_popup(&popup, pointer_anchor());
            None
        });
    }
    {
        let engine = engine.clone();
        let menu = gtk::Menu::new();
        let stop = gtk::MenuItem::with_label("Stop speaking");
        stop.connect_activate({
            let engine = engine.clone();
            move |_| engine.stop()
        });
        let quit = gtk::MenuItem::with_label("Quit ktts");
        quit.connect_activate(move |_| {
            engine.shutdown();
            let _ = std::fs::remove_file(crate::ipc::socket_path());
            gtk::main_quit();
        });
        menu.append(&stop);
        menu.append(&quit);
        menu.show_all();
        icon.connect_local("popup-menu", false, move |args| {
            let button = args[1].get::<u32>().unwrap_or(3);
            let time = args[2].get::<u32>().unwrap_or(0);
            menu.popup_easy(button, time);
            None
        });
    }

    // Poll state for the icon colour and drain popup requests from the socket thread.
    let tick = Cell::new(0u32);
    let last_key = Cell::new(u32::MAX);
    glib::timeout_add_local(Duration::from_millis(150), move || {
        while popup_rx.try_recv().is_ok() {
            toggle_popup(&popup, None);
        }
        let s = engine.status();
        tick.set(tick.get().wrapping_add(1));
        let (rgb, pulse, key) = match (s.state.as_str(), s.speaking) {
            (_, true) => (
                [0xff, 0x78, 0x3d],
                (tick.get() % 6) as f32 / 5.0,
                10 + tick.get() % 6,
            ),
            ("warm", _) => ([0x3f, 0xb9, 0x79], 0.0, 1),
            ("warming", _) => ([0xe5, 0xa9, 0x3b], 0.0, 2),
            _ => ([0x8c, 0x8c, 0x8c], 0.0, 0),
        };
        if key != last_key.get() {
            last_key.set(key);
            icon.set_property("pixbuf", dot(rgb, pulse));
            icon.set_property(
                "tooltip-text",
                format!("Kokoro TTS · {} {}", s.state, s.provider).trim_end(),
            );
        }
        glib::ControlFlow::Continue
    });

    gtk::main();
    Ok(())
}

/// Close the popup if it is open, else open it. `anchor` is its top-right corner in physical pixels;
/// the popup converts it to points itself because only winit knows the scale factor.
fn toggle_popup(popup: &RefCell<Option<Child>>, anchor: Option<(i32, i32)>) {
    let mut slot = popup.borrow_mut();
    if let Some(child) = slot.as_mut() {
        if matches!(child.try_wait(), Ok(None)) {
            let _ = child.kill();
            let _ = child.wait();
            *slot = None;
            return;
        }
    }
    let (right, top) = anchor.or_else(top_right).unwrap_or((800, 40));
    let exe = std::env::current_exe().unwrap_or_else(|_| "ktts".into());
    match Command::new(exe)
        .args(["popup-window", "--anchor", &format!("{right},{top}")])
        .spawn()
    {
        Ok(child) => *slot = Some(child),
        Err(e) => crate::engine::notify(&format!("cannot open popup: {e}")),
    }
}

/// Just under the mouse (a click on the tray icon), right edge kept inside that monitor.
fn pointer_anchor() -> Option<(i32, i32)> {
    let display = gtk::gdk::Display::default()?;
    let (_, px, py) = display.default_seat()?.pointer()?.position();
    let area = display.monitor_at_point(px, py)?.geometry();
    Some(((px + 40).min(area.x() + area.width() - 8), py + 18))
}

fn top_right() -> Option<(i32, i32)> {
    let display = gtk::gdk::Display::default()?;
    let area = display
        .primary_monitor()
        .or_else(|| display.monitor(0))?
        .geometry();
    // 40 px clears polybar (top bar)
    Some((area.x() + area.width() - 12, area.y() + 40))
}

/// 22 px tray icon: a filled dot with a soft ring; `pulse` (0..1) grows the ring while speaking.
fn dot(rgb: [u8; 3], pulse: f32) -> Pixbuf {
    const N: i32 = 22;
    let mut px = vec![0u8; (N * N * 4) as usize];
    let c = (N as f32 - 1.0) / 2.0;
    let ring = 9.0 + pulse * 1.5;
    for y in 0..N {
        for x in 0..N {
            let d = ((x as f32 - c).powi(2) + (y as f32 - c).powi(2)).sqrt();
            let core = (5.5 - d).clamp(0.0, 1.0); // anti-aliased edge
            let halo = (1.0 - (d - ring).abs()).clamp(0.0, 1.0) * 0.55;
            let a = core.max(halo);
            let i = ((y * N + x) * 4) as usize;
            px[i..i + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], (a * 255.0) as u8]);
        }
    }
    Pixbuf::from_bytes(
        &glib::Bytes::from_owned(px),
        Colorspace::Rgb,
        true,
        8,
        N,
        N,
        N * 4,
    )
}
