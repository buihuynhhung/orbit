// Offline reduction of frame counts only. No desktop access or event collection.
const fs = require("node:fs");

function summarize(fps, input) {
  const frames = input.trim().split(/\s+/);
  if (!Number.isSafeInteger(fps) || fps < 240 || fps > 100000 ||
      frames.length !== 40 || frames.some(n => !/^[1-9]\d{0,7}$/.test(n))) {
    throw new Error("Use integer fps >= 240 and exactly 40 positive frame counts.");
  }
  const sorted = frames.map(Number).sort((a, b) => a - b);
  const p95 = sorted[Math.ceil(0.95 * sorted.length) - 1];
  const ms = n => (1000 * n / fps).toFixed(2);
  const verdict = (p95 + 1) * 1000 <= 150 * fps ? "PASS" :
    (p95 - 1) * 1000 > 150 * fps ? "FAIL" : "INCONCLUSIVE";
  return `n=40 p95=${ms(p95)} ms ±${ms(1)} ms max=${ms(sorted[39])} ms ${verdict}`;
}

if (require.main === module) {
  try {
    console.log(summarize(Number(process.argv[2]), fs.readFileSync(0, "utf8")));
  } catch {
    console.error("Expected fps >= 240 and 40 positive integer frame counts on stdin.");
    process.exitCode = 1;
  }
}
module.exports = summarize;
