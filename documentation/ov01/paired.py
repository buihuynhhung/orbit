"""Paired single-pass audit. No hypothesis or audio is exported."""
import hashlib
import json
from pathlib import Path
import sys
import time

import numpy as np
import psutil
from scipy.io import wavfile

import bench
import gate

ROOT = bench.ROOT


def read_clips():
    for manifest in ("manifest.json", "extra.json"):
        items = json.loads((ROOT / manifest).read_bytes())
        frozen = json.loads(Path(__file__).with_name(manifest).read_bytes())
        if items != frozen:
            raise ValueError("Unexpected fixture set")
        for item in items:
            path = ROOT / (item["key"] + ".wav")
            if hashlib.sha256(path.read_bytes()).hexdigest() != item["sha256"]:
                raise ValueError(path.name)
            rate, pcm = wavfile.read(path)
            if rate != 16000 or pcm.ndim != 1 or pcm.dtype != np.int16:
                raise ValueError(path.name)
            yield item, pcm.astype(np.float32) / 32768


def timed(func, *args):
    start = time.perf_counter()
    value = func(*args)
    return value, round((time.perf_counter() - start) * 1000, 2)


def main(size, engine):
    clips = list(read_clips())
    tag = f"{size}-{engine}"
    if engine == "vad":
        run, load_ms = timed(gate.load, ROOT / "silero_vad.onnx")
    else:
        run, load_ms = timed(bench.load, engine, size)
    run(clips[0][1])
    rows = {}
    for item, audio in clips:
        out, ms = timed(run, audio)
        row = item["row"]
        if engine == "vad":
            values = dict(accepted=out)
        elif row:
            ref = bench.norm(" ".join(s[3:] for s in row)).replace(" ", "")
            values = dict(counts=[*bench.score(row, out),
                                  bench.distance(ref, bench.norm(out).replace(" ", "")), len(ref)])
        else:
            values = dict(false=bool(out.strip()))
        rows[item["key"]] = dict(ms=ms, **values)
    if sys.platform == "win32":
        peak = psutil.Process().memory_info().peak_wset / 2**20
    else:
        import resource
        peak = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1024
    result = dict(load_ms=load_ms, peak_mib=round(peak, 1), rows=rows)
    (ROOT / (tag + ".json")).write_text(json.dumps(result, indent=2), encoding="utf8")
    print(tag, len(rows), load_ms, round(peak, 1), flush=True)


if __name__ == "__main__":
    main(*sys.argv[1:])
