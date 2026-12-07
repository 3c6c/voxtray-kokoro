"""Kokoro synthesis worker for ktts.

stdin:  JSON lines  {"op":"speak","id":N,"text":..,"voice":[[name,weight],..],"speed":s,"lang":..}
                    {"op":"cancel","id":N}
stdout: frames      tag:u8 | id:u32 LE | len:u32 LE | payload
        R ready ({"provider":..,"voices":[..]})  A audio (f32 LE mono 24 kHz)  E end  X error (utf-8)
"""

import json
import os
import queue
import re
import struct
import sys
import threading

MODEL_DIR = os.path.expanduser("~/.local/share/models/kokoro-tts")
SENTENCE_PAUSE = 0.25  # seconds of silence between sentences

_out = sys.stdout.buffer
_out_lock = threading.Lock()


def frame(tag: bytes, rid: int, payload: bytes = b"") -> None:
    with _out_lock:
        _out.write(tag + struct.pack("<II", rid, len(payload)) + payload)
        _out.flush()


def split_sentences(text: str) -> list[str]:
    # Split after . ! ? (and CJK 。！？) or on blank lines, so the first audio arrives after one sentence
    parts = re.split(r"(?<=[.!?。！？])\s+|\n\s*\n", text)
    return [p.strip() for p in parts if p.strip()]


def load():
    import onnxruntime as rt
    from kokoro_onnx import Kokoro

    rt.preload_dlls()  # use the CUDA/cuDNN wheels installed in this venv
    rt.set_default_logger_severity(3)  # hide ORT's memcpy/scatter perf warnings
    sess = rt.InferenceSession(
        os.path.join(MODEL_DIR, "kokoro-v1.0.onnx"),
        providers=["CUDAExecutionProvider", "CPUExecutionProvider"],
    )
    provider = "CUDA" if sess.get_providers()[0] == "CUDAExecutionProvider" else "CPU"
    kokoro = Kokoro.from_session(sess, os.path.join(MODEL_DIR, "voices-v1.0.bin"))
    kokoro.create("Hi.", "af_heart")  # first run pays CUDA kernel setup (~0.8 s); do it before reporting ready
    return kokoro, provider


def blend(kokoro, voice):
    known = set(kokoro.get_voices())
    if bad := [name for name, _ in voice if name not in known]:
        raise ValueError(f"unknown voice: {', '.join(bad)}")
    total = sum(w for _, w in voice) or 1.0
    return sum(kokoro.get_voice_style(name) * (w / total) for name, w in voice)


def main() -> None:
    import numpy as np

    kokoro, provider = load()
    frame(b"R", 0, json.dumps({"provider": provider, "voices": kokoro.get_voices()}).encode())

    jobs: queue.Queue = queue.Queue()
    cancelled: set[int] = set()

    def reader():
        for line in sys.stdin:
            try:
                msg = json.loads(line)
            except json.JSONDecodeError as e:
                frame(b"X", 0, f"bad request: {e}".encode())
                continue
            if msg.get("op") == "cancel":
                cancelled.add(msg["id"])
            else:
                jobs.put(msg)
        jobs.put(None)  # stdin closed: daemon is gone

    threading.Thread(target=reader, daemon=True).start()
    silence = np.zeros(int(24000 * SENTENCE_PAUSE), dtype=np.float32).tobytes()

    while (msg := jobs.get()) is not None:
        rid = msg.get("id", 0)
        try:
            style = blend(kokoro, msg["voice"])
            for sentence in split_sentences(msg["text"]):
                if rid in cancelled:
                    break
                audio, _ = kokoro.create(sentence, style, speed=msg["speed"], lang=msg["lang"])
                frame(b"A", rid, audio.astype("<f4").tobytes() + silence)
        except Exception as e:  # report and keep serving; one bad request must not kill the warm model
            frame(b"X", rid, str(e).encode())
        cancelled.discard(rid)
        frame(b"E", rid)


def selftest() -> None:
    assert split_sentences("Hi there. How are you? Fine!") == ["Hi there.", "How are you?", "Fine!"]
    assert split_sentences("a\n\nb") == ["a", "b"]
    assert split_sentences("  ") == []
    import time

    t = time.time()
    kokoro, provider = load()
    print(f"provider={provider} load={time.time() - t:.2f}s")
    style = blend(kokoro, [["af_heart", 0.7], ["am_adam", 0.3]])
    for i in range(2):
        t = time.time()
        audio, sr = kokoro.create("Hello, this is a test.", style, speed=1.0, lang="en-us")
        print(f"synth#{i} {time.time() - t:.2f}s -> {len(audio) / sr:.2f}s audio")
    assert len(audio) > sr // 2


if __name__ == "__main__":
    selftest() if "--selftest" in sys.argv else main()
