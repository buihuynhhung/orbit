"""Combine per-clip ASR and VAD measurements without re-decoding accepted clips."""
import json
import statistics
from pathlib import Path

import bench

HERE = Path(__file__).parent


def gated(row, raw, decision):
    ms = decision["ms"]
    if decision["accepted"]:
        return {**raw, "ms": raw["ms"] + ms}
    if not row:
        return dict(ms=ms, false=False)
    n = sum(len(bench.norm(s[3:]).replace(" ", "")) for s in row)
    return dict(ms=ms, counts=[*bench.score(row, ""), n, n])


def summarize(rows):
    times = [r["ms"] for r in rows]
    return dict(n=len(rows), median_ms=round(statistics.median(times), 2),
                p95_ms=round(bench.p95(times), 2),
                totals=list(map(sum, zip(*(r["counts"] for r in rows)))))


def read(tag):
    return json.loads((bench.ROOT / (tag + ".json")).read_bytes())


def main():
    items = {x["key"]: x["row"] for name in ("manifest", "extra")
             for x in json.loads((HERE / (name + ".json")).read_bytes())}
    vad = read("shared-vad")
    decisions = vad["rows"]
    if decisions.keys() != items.keys():
        raise ValueError("VAD fixture mismatch")
    results = {}
    runs = [(size, engine) for size in ("base", "small")
            for engine in ("int8", "onnx", "int8-30", "cpp")]
    runs.append(("small", "cpp-q5_1"))
    for size, engine in runs:
        tag = size + "-" + engine
        raw = read(tag)
        rows = raw.pop("rows")
        if rows.keys() != items.keys():
            raise ValueError(tag)
        result = results[tag] = raw
        result["controls"] = {k: r["false"] for k, r in rows.items() if not items[k]}
        for label, prefixes in (("vi", ("vi-",)), ("en", ("en-",)),
                                ("original", ("mix-",)), ("added", ("extra-",)),
                                ("mixed", ("mix-", "extra-"))):
            keys = [k for k in items if k.startswith(prefixes)]
            plain = summarize([rows[k] for k in keys])
            combined = summarize([gated(items[k], rows[k], decisions[k]) for k in keys])
            if plain["totals"] == combined["totals"]:
                combined.pop("totals")
            result[label] = dict(**plain, with_gate=combined)
        print(tag, result["mixed"]["totals"], result["mixed"]["with_gate"]["p95_ms"])
    path = bench.ROOT / "comparison.json"
    path.write_text(json.dumps(dict(vad=vad, engines=results), indent=2), encoding="utf8")


if __name__ == "__main__":
    main()
