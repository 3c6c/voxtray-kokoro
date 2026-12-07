# voxtray-kokoro

Speak any text on your Linux desktop with [Kokoro](https://huggingface.co/hexgrad/Kokoro-82M), running locally on your GPU.
Highlight a paragraph anywhere and press a hotkey, pipe text in from the terminal, or open the tray popup.

The binary is called **`ktts`**.

<p align="center">
  <img src="docs/screenshots/popup.png" width="300" alt="ktts popup with text, voice picker, blend, speed, pitch and volume controls">
  &nbsp;
  <img src="docs/screenshots/speaking.png" width="300" alt="ktts popup while speaking, with the output meter lit">
  &nbsp;
  <img src="docs/screenshots/voices.png" width="300" alt="Voice picker grouped by language and gender">
</p>

## Features

- **Fast after the first request.** The model loads on first use (about 2 s cold start). After that, speech starts about 0.17 s after you trigger it.
  Text is generated and played sentence by sentence, so long articles start immediately.
- **Runs on the GPU** (ONNX Runtime CUDA), and falls back to the CPU on its own if CUDA isn't available.
- **Frees GPU memory when idle.** After 15 idle minutes (configurable) the model unloads and its ~750 MB of GPU memory is freed.
- **Speak selected text from anywhere:** `Super+S` reads the selected text in any app.
  Press it again to pause, and again to resume from where it stopped.
  `Super+Shift+S` replays from the start.
- **Tray popup:** type or paste text and choose
  - any of the 54 Kokoro voices, grouped by language and gender, each with a ▶ sample button
  - a blend of two voices (for example 70% Heart + 30% George)
  - speed (0.5–2×), pitch (±6 semitones) and volume
- **Terminal:** `ktts speak "hello"`, `cat notes.txt | ktts speak`, `ktts stop`.

## Requirements

- Linux with X11 and a system tray that supports XEmbed (polybar, stalonetray, trayer, xfce4-panel, …)
- NVIDIA GPU with a recent driver for GPU speed (optional; without one it runs on the CPU)
- [Rust](https://rustup.rs) and [uv](https://docs.astral.sh/uv/)
- System packages: GTK 3, ALSA/PipeWire, `xclip`, `notify-send` (libnotify)
- The Kokoro model files `kokoro-v1.0.onnx` and `voices-v1.0.bin` from the
  [kokoro-onnx releases](https://github.com/thewh1teagle/kokoro-onnx/releases), placed in
  `~/.local/share/models/kokoro-tts/`

## Install

```sh
git clone git@github.com:3c6c/voxtray-kokoro.git ~/tools/ktts
cd ~/tools/ktts
./install.sh
```

`install.sh` does the following:

1. Creates a Python 3.12 environment at `~/.local/share/ktts/venv` with `kokoro-onnx` and `onnxruntime-gpu` (which brings its own CUDA and cuDNN libraries).
2. Runs the worker self-test. It should print `provider=CUDA`.
3. Runs the unit tests.
4. Installs `ktts` to `~/.cargo/bin`.

The worker script's path is built into the binary. If you move the repo, run `./install.sh` again.

### Hotkeys and autostart

Bind the hotkeys in your window manager. For xmonad (`EZConfig`):

```haskell
("M-s",   spawn "$HOME/.cargo/bin/ktts toggle"),              -- speak selection / pause / resume
("M-S-s", spawn "$HOME/.cargo/bin/ktts replay"),            -- replay from the start
("M-C-s", spawn "$HOME/.cargo/bin/ktts popup --selection"), -- popup pre-filled with the selection
```

Make the popup float, and start the daemon at login:

```haskell
myManageHook = composeAll [ className =? "ktts" --> doFloat, ... ]
myStartupHook = spawnOnce "$HOME/.cargo/bin/ktts daemon >> $HOME/.cache/ktts.log 2>&1"
```

Other window managers work the same way: bind keys to `ktts toggle`, `ktts replay` and `ktts popup --selection`, and float windows with class `ktts`.
Starting the daemon at login is optional, because any `ktts` command starts it if it isn't running.

## Usage

| Command | What it does |
|---|---|
| `ktts toggle` | Speak the selected text. Run it again to pause, and again to resume. Selecting new text while paused speaks the new text. |
| `ktts replay` | Speak from the start: the selected text, or the last spoken text if nothing is selected |
| `ktts popup [--selection]` | Open or close the popup, optionally pre-filled with the selected text |
| `ktts speak [TEXT…]` | Speak `TEXT`, or read it from stdin when `TEXT` is missing or `-` |
| `ktts pause` / `ktts stop` | Pause or resume / stop and discard the queued speech |
| `ktts status` | Engine state as JSON (`cold` / `warming` / `warm`, GPU or CPU, speaking, level) |
| `ktts quit` | Stop the daemon and unload the model |

**Popup:**
- **Keys:** `Ctrl+Enter` speaks, `Esc` closes.
- **Sliders:** double-click a slider to reset it.
- **Opening it warms the model,** so it's loaded by the time you've finished typing.

**Tray icon:**
- **Colors:** grey when cold, amber while loading, green when warm, pulsing orange while speaking.
- **Clicks:** left-click opens the popup; right-click gives Stop and Quit.

## Configuration

Settings from the popup are saved to `~/.config/ktts/config.json`:

```json
{
  "voice": "af_heart",
  "blend_enabled": false,
  "blend_voice": "am_adam",
  "blend_mix": 0.3,
  "speed": 1.0,
  "pitch": 0.0,
  "volume": 0.8,
  "idle_minutes": 15
}
```

The language comes from the voice prefix: `a` US English, `b` UK English, `e` Spanish, `f` French,
`h` Hindi, `i` Italian, `j` Japanese, `p` Brazilian Portuguese, `z` Mandarin. The second letter is `f` (female) or `m` (male).

## How it works

```
 Super+S / terminal / tray click
              │
              ▼
   ktts (client) ──Unix socket──▶ ktts daemon ──spawns──▶ ktts popup-window (egui)
                                   │      ▲                    │
                                   │      └── status polling ──┘
                         JSON lines│      │binary audio frames
                                   ▼      │
                            worker/ktts_worker.py (kokoro-onnx on CUDA)
```

- **The daemon** (`src/engine.rs`) starts the Python worker on the first request. It streams each sentence's audio into a rodio sink as soon as it's ready, and kills the worker after the idle timeout.
- **Pitch** is changed without an audio-processing library: playback is sped up by the pitch factor *r*, and Kokoro is asked for speed ÷ *r*, so the tempo stays the same.
- **The tray icon** uses GTK's XEmbed `GtkStatusIcon`, because bars like polybar don't show the newer D-Bus tray icons.
- **The popup** is a separate process, opened and closed by the daemon. It talks to the daemon from a background thread, so a slow daemon never freezes it.

### Project layout

| Path | Purpose |
|---|---|
| `src/main.rs` | Command-line entry point and subcommands, reading the X selection |
| `src/ipc.rs` | Socket protocol; starts the daemon automatically when needed |
| `src/engine.rs` | Worker lifecycle, request ids, cancel, pause/resume decision, idle unload |
| `src/audio.rs` | rodio output, stop/pause, volume, level meter |
| `src/config.rs` | Settings file, voice metadata, speed/pitch calculation |
| `src/tray.rs` | XEmbed tray icon and popup process control |
| `src/ui.rs` | The popup screen |
| `src/theme.rs` | Colors, spacing, fonts and type scale |
| `src/widgets.rs` | Painted icons, buttons, switch and segmented meter |
| `worker/ktts_worker.py` | Kokoro inference worker (`--selftest` to check the GPU) |
| `install.sh` | Sets up the Python environment, runs the tests, installs the binary |

### Files on your system

| Path | Purpose |
|---|---|
| `~/.cargo/bin/ktts` | The installed binary |
| `~/.local/share/ktts/venv/` | Python environment with the GPU runtime |
| `~/.local/share/models/kokoro-tts/` | Model and voices (yours; only read) |
| `~/.config/ktts/config.json` | Settings |
| `~/.cache/ktts.log` | Daemon and worker log |
| `$XDG_RUNTIME_DIR/ktts.sock` | Daemon socket |

## Troubleshooting

- **The status line says `CPU` instead of `GPU`:** run
  `~/.local/share/ktts/venv/bin/python -I worker/ktts_worker.py --selftest` and check `~/.cache/ktts.log`.
- **The first speech after installing takes ~8 s:** CUDA compiles its kernels for your GPU once and caches them, so later starts are fast.
- **No tray icon:** your bar needs an XEmbed system tray (for polybar, the `internal/tray` module).
- **The popup is tiled instead of floating:** add the `className =? "ktts" --> doFloat` rule above.

## Uninstall

```sh
ktts quit
rm -rf ~/.cargo/bin/ktts ~/.local/share/ktts ~/.config/ktts ~/.cache/ktts.log
```

Then remove the hotkey, float rule and autostart lines from your window manager config.

## Credits

- [Kokoro-82M](https://huggingface.co/hexgrad/Kokoro-82M) by hexgrad, and
  [kokoro-onnx](https://github.com/thewh1teagle/kokoro-onnx) by thewh1teagle
- Fonts: Plus Jakarta Sans and JetBrains Mono, both under the SIL Open Font License 1.1 (see `assets/fonts/OFL-Notice.txt`)
