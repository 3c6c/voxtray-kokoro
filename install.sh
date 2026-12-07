#!/usr/bin/env bash
# Install ktts: GPU Python venv for the Kokoro worker + the Rust binary into ~/.cargo/bin.
# Leaves the existing `kokoro-tts` uv tool (CPU) untouched.
set -euo pipefail
cd "$(dirname "$0")"

VENV="$HOME/.local/share/ktts/venv"
MODELS="$HOME/.local/share/models/kokoro-tts"

for f in kokoro-v1.0.onnx voices-v1.0.bin; do
    [[ -f "$MODELS/$f" ]] || { echo "missing $MODELS/$f" >&2; exit 1; }
done

[[ -x "$VENV/bin/python" ]] || uv venv "$VENV" --python 3.12
# kokoro-onnx depends on the CPU `onnxruntime`, which would shadow onnxruntime-gpu (same module name): never install it.
VIRTUAL_ENV="$VENV" uv pip install --override worker/overrides.txt kokoro-onnx "onnxruntime-gpu[cuda,cudnn]"

"$VENV/bin/python" -I worker/ktts_worker.py --selftest

cargo test --release
cargo install --path . --locked
echo "Installed: $(command -v ktts || echo "$HOME/.cargo/bin/ktts")"
