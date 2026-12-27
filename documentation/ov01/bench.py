"""OV-01. Local models only. Emit metrics, never recognition text."""
import hashlib
import json
import math
import re
import statistics
import sys
import time
import unicodedata
from pathlib import Path

ROOT = Path("results/tmp/ov01")


def norm(text):
    return " ".join(re.findall(r"[^\W_]+", unicodedata.normalize("NFC", text).casefold()))


def matrix(a, b):
    d = [list(range(len(b) + 1))]
    for i, x in enumerate(a, 1):
        row = [i]
        for j, y in enumerate(b, 1):
            row.append(min(row[-1]+1, d[-1][j]+1, d[-1][j-1]+(x != y)))
        d.append(row)
    return d


def distance(a, b):
    return matrix(a, b)[-1][-1]


def score(row, text):
    words = [(w, s[:2]) for s in row for w in norm(s[3:]).split()]
    a = [w for w, _ in words]
    b = norm(text).split()
    terms = [norm(s[3:]) for s in row if s.startswith("en:")]
    hits = sum(" "+t+" " in " "+" ".join(b)+" " for t in terms)
    d = matrix(a, b)
    i, j = len(a), len(b)
    vi = []
    while i or j:
        if i and j and d[i][j] == d[i-1][j-1] + (a[i-1] != b[j-1]):
            i -= 1
            j -= 1
            if words[i][1] == "vi":
                vi.append(b[j])
        elif i and d[i][j] == d[i-1][j] + 1:
            i -= 1
        else:
            j -= 1
            if words and words[max(0, i-1)][1] == "vi":
                vi.append(b[j])
    ref = "".join(w for w, lang in words if lang == "vi")
    return d[-1][-1], len(a), distance(ref, "".join(reversed(vi))), len(ref), hits, len(terms)


def p95(times):
    return sorted(times)[math.ceil(len(times)*0.95)-1]


def settings(engine):
    if engine not in ("onnx", "int8", "onnx-30", "int8-30"):
        raise ValueError(engine)
    suffix = ".int8.onnx" if engine.startswith("int8") else ".onnx"
    return suffix, "30" if engine.endswith("-30") else None


def model_prefix(size):
    if size not in ("base", "small"):
        raise ValueError(size)
    return ROOT / f"sherpa-onnx-whisper-{size}/{size}-"


def cpp_model_path(size, engine="cpp"):
    if size not in ("base", "small"):
        raise ValueError(size)
    if engine == "cpp":
        return ROOT / f"ggml-{size}.bin"
    if engine == "cpp-q5_1" and size == "small":
        return ROOT / "ggml-small-q5_1.bin"
    raise ValueError(f"{size}-{engine}")


def load(engine, size="base"):
    if engine in ("cpp", "cpp-q5_1"):
        from pywhispercpp.model import Model
        path = cpp_model_path(size, engine)
        assert path.is_file()
        model = Model(str(path.resolve()), context_params={"use_gpu": False},
                      n_threads=4, language="auto", translate=False, no_context=True,
                      temperature_inc=0.0, print_progress=False)
        return lambda x: " ".join(s.text for s in model.transcribe(x))
    prefix = str(model_prefix(size))
    import sherpa_onnx
    suffix, limit = settings(engine)
    model = sherpa_onnx.OfflineRecognizer.from_whisper(
        encoder=prefix+"encoder"+suffix, decoder=prefix+"decoder"+suffix,
        tokens=prefix+"tokens.txt", language="", task="transcribe",
        provider="cpu", num_threads=4)

    def run(x):
        stream = model.create_stream()
        if limit:
            stream.set_option("max_tokens_per_second", limit)
        stream.accept_waveform(16000, x)
        model.decode_stream(stream)
        return stream.result.text
    return run


def main(engine):
    import numpy as np
    import psutil
    from scipy.io import wavfile
    manifest = (ROOT / "manifest.json").read_bytes()
    clips = []
    for item in json.loads(manifest):
        path = ROOT / (item["key"]+".wav")
        assert hashlib.sha256(path.read_bytes()).hexdigest() == item["sha256"]
        rate, data = wavfile.read(path)
        assert rate == 16000 and data.ndim == 1 and data.dtype == np.int16
        clips.append((item, data.astype(np.float32)/32768))
    start = time.perf_counter()
    run = load(engine)
    result = dict(engine=engine, manifest=hashlib.sha256(manifest).hexdigest(),
                  load_ms=round(1000*(time.perf_counter()-start)))
    run(clips[0][1])
    groups = {}
    for repeat in range(3):
        for item, audio in clips:
            start = time.perf_counter()
            text = run(audio)
            ms = round(1000*(time.perf_counter()-start), 1)
            group = item["key"].split("-")[0]
            g = groups.setdefault(group, dict(times=[], counts=[], false=0))
            g["times"].append(ms)
            if not item["row"]:
                g["false"] += int(bool(text.strip()))
            elif repeat == 0:
                ref = norm(" ".join(s[3:] for s in item["row"])).replace(" ", "")
                g["counts"].append((*score(item["row"], text),
                                    distance(ref, norm(text).replace(" ", "")), len(ref)))
    for g in groups.values():
        times = g.pop("times")
        g.update(n=len(times)//3, median_ms=round(statistics.median(times), 1),
                 p95_ms=p95(times), totals=list(map(sum, zip(*g.pop("counts")))))
    if sys.platform == "win32":
        peak = psutil.Process().memory_info().peak_wset / 2**20
    else:
        import resource
        peak = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1024
    result.update(peak_mib=round(peak, 1), groups=groups)
    (ROOT / (engine+".json")).write_text(json.dumps(result, indent=2), encoding="utf8")
    print(json.dumps(result))


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("Expected cpp, onnx, int8, onnx-30 or int8-30")
    main(sys.argv[1])
