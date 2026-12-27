# OV-01 CPU trial

Run from the repository root in a disposable environment. Only the setup step needs network access. Models and synthetic WAVs stay under ignored `results/tmp/ov01`. No Orbit binary, provider credentials, recorder, device capture or private data are needed.

## Windows x64 setup

Use Python 3.11 and PowerShell 7. The asset list records the exact bytes from the first run. Stop if a source changes. Review licenses before redistributing any asset.

```powershell
$d = 'results/tmp/ov01'
uv venv --python 3.11 "$d/venv"
$py = "$d/venv/Scripts/python.exe"
uv pip install --python $py --only-binary :all: pywhispercpp==1.5.3 sherpa-onnx==2.0.4 sherpa-onnx-core==2.0.4 piper-tts==1.9.2 onnxruntime==1.32.0 numpy==2.4.6 scipy==1.17.1 psutil==7.2.2
$assets = Get-Content documentation/ov01/assets.json -Raw | ConvertFrom-Json -AsHashtable
foreach ($name in $assets.Keys) {
    $url, $hash = $assets[$name]
    if (!(Test-Path "$d/$name")) { curl.exe -fLsS $url -o "$d/$name" }
    if ((Get-FileHash "$d/$name" -Algorithm SHA256 -ErrorAction Stop).Hash -ne $hash) { throw $name }
}
tar -xf "$d/base.tar.bz2" -C $d
tar -xf "$d/small.tar.bz2" -C $d
```

## Offline run

Block network access for the workers. Generate fixtures once and keep the same WAVs and manifest across all runs and target machines. Do not pass personal recordings. A fresh generation may vary with the synthesis backend. Compare manifest digests before combining results. The reference JSON is formatted with a trailing newline for Git. To reproduce the recorded digest, serialize the parsed array using Python `json.dumps(rows, indent=2).replace("\n", "\r\n").encode("utf8")` without a trailing newline.

```powershell
& $py -B -m unittest discover -s documentation/ov01
& $py -B documentation/ov01/fixtures.py
foreach ($engine in 'cpp','onnx','int8','onnx-30','int8-30') {
    & $py -B documentation/ov01/bench.py $engine
    if ($LASTEXITCODE) { throw $engine }
}
```

## Protocol

- Six Vietnamese and six English controls, eight stitched bilingual clips, four seconds each of silence and seeded white noise. One Vietnamese voice at two speeds and two English voices. Every switch uses a 60 ms gap between trimmed spans. The switch language and speaker change together. These samples cannot predict single-speaker bilingual performance.
- Use mono 16 kHz signed PCM16. Verify each file hash before loading the model. Run each engine in its own process with four inference threads, automatic language detection, greedy transcription and no translation. No language hints at switches.
- The two additional -30 runs raise the sherpa-onnx token cap from 6 to 30 per second to test truncation. All other settings stay fixed.
- One untimed warm-up, then three passes in manifest order. Measure quality on pass one, control false positives and latency on all three. Nearest-rank p95 includes recognition only. Load includes binding import and model construction after WAV loading. OS caches may be warm. Peak process memory includes Python, inputs and libraries.
- Normalize Unicode NFC, case-fold, split at punctuation and whitespace, retain accents. No acronym or spelling aliases. WER counts whitespace tokens, including Vietnamese syllables. CER excludes spaces. Mixed Vietnamese CER projects recognized words onto Vietnamese spans using minimum word edit distance, preferring diagonals then deletions and assigning insertions to the preceding span. Treat boundary errors as approximate. English hits require a contiguous exact token sequence anywhere in the same clip for each marked English span.
- Each JSON group stores totals in order: word edits, reference words, Vietnamese character edits, Vietnamese characters, matched English spans, reference English spans, all character edits, all characters. Divide each numerator by its denominator. Only use span match on the mixed set. False positives count nonempty outputs. Transcripts stay in memory.
- Provisional comparison targets are WER at most 25% per group, Vietnamese CER at most 15%, mixed English hits at least 85%, warm p95 at most 3 s per clip, peak RAM at most 1 GiB, model download at most 250 MiB and no false silence transcript. These are exploratory targets pending agreement.

## Paired Base and Small trial

Run the setup and generate the original WAVs once as above. Preserve the first pilot files if they already exist. The paired runner checks both manifests against the frozen references and verifies every WAV before loading a model. Run sequentially from the repository root.

```powershell
& $py -B documentation/ov01/fixtures.py --extra
& $py -B documentation/ov01/paired.py shared vad
foreach ($size in 'base','small') {
    foreach ($engine in 'int8','onnx','int8-30','cpp') {
        & $py -B documentation/ov01/paired.py $size $engine
        if ($LASTEXITCODE) { throw "$size-$engine" }
    }
}
& $py -B documentation/ov01/paired.py small cpp-q5_1
if ($LASTEXITCODE) { throw "small-cpp-q5_1" }
& $py -B documentation/ov01/compare.py
& $py -B documentation/ov01/stress.py
```

This follow-up uses one warm-up and one pass per configuration. The separate VAD process uses one ONNX Runtime thread and resets state on every clip. A positive decision retains the entire clip, including short pauses. The paired comparison decodes even the controls once to measure false outputs without gating. It then applies the same decisions to every recognizer. Rejected speech is scored as deletions. For accepted clips, estimated gated latency adds the measured gate and recognition times per clip before computing percentiles. No simultaneous memory or integrated UI timings are implied.

The generated `comparison.json` stays under the ignored trial directory. Each group uses the original totals layout. Gated groups omit totals when unchanged. The stress checks only measure detection, using -40 dB gain, seeded white noise at 10 dB nominal SNR before clipping, a hum and an intermittent tone.
