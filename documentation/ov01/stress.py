"""Additional VAD-only probes. No ASR quality claims on these variants."""
import json

import numpy as np

import gate
from bench import ROOT
from paired import read_clips


def variants(audio, seed):
    noise = np.random.default_rng(seed).standard_normal(len(audio)).astype(np.float32)
    noise *= np.sqrt(np.mean(audio**2) / (10 * np.mean(noise**2)))
    return audio * 0.01, np.clip(audio + noise, -1, 1)


def main():
    detect = gate.load(ROOT / "silero_vad.onnx")
    misses = {"quiet": [], "noisy": []}
    count = 0
    for index, (item, audio) in enumerate(read_clips()):
        if not item["row"]:
            continue
        count += 1
        for label, signal in zip(misses, variants(audio, 141 + index)):
            if not detect(signal):
                misses[label].append(item["key"])
    t = np.arange(64000) / 16000
    probes = {"hum": 0.1 * np.sin(2*np.pi*60*t),
              "beep": 0.1 * np.sin(2*np.pi*1000*t) * ((t % 1) < 0.15)}
    false = [k for k, v in probes.items() if detect(v.astype(np.float32))]
    print(json.dumps(dict(n=count, missed=misses, false_positives=false)))


if __name__ == "__main__":
    main()
