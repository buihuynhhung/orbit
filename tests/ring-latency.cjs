const test = require("node:test");
const assert = require("node:assert/strict");
const summarize = require("../scripts/ring-latency.cjs");

test("uses nearest rank, numeric sorting and a one-frame uncertainty", () => {
  const trial = n => [120, n, 90, ...Array(37).fill(9)].join("\n");
  assert.match(summarize(240, trial(35)), /p95=145.83 ms ±4.17 ms max=500.00 ms PASS$/);
  assert.match(summarize(240, trial(36)), /INCONCLUSIVE$/);
  assert.match(summarize(240, trial(38)), /FAIL$/);
});

test("rejects short, invalid and low-rate samples without echoing input", () => {
  for (const input of ["1 ".repeat(39), "1 ".repeat(41), "0 ".repeat(40), "invalid ".repeat(40)]) {
    assert.throws(() => summarize(240, input), /40 positive/);
  }
  assert.throws(() => summarize(60, "1 ".repeat(40)));
});
