import unittest
import bench


class Metrics(unittest.TestCase):
    def test_extended_suite(self):
        import fixtures
        self.assertGreaterEqual(len(fixtures.EXTRA), 8)
        for row in fixtures.EXTRA:
            self.assertEqual({s[:3] for s in row}, {"vi:", "en:"})
        self.assertEqual(bench.model_prefix("small").name, "small-")
        self.assertEqual(bench.cpp_model_path("small", "cpp-q5_1").name, "ggml-small-q5_1.bin")
        with self.assertRaises(ValueError):
            bench.model_prefix("small.en")
        with self.assertRaises(ValueError):
            bench.cpp_model_path("base", "cpp-q5_1")

    def test_gate(self):
        import gate
        self.assertFalse(gate.speech([0.9, 0.1, 0.8, 0.7]))
        self.assertTrue(gate.speech([0.1, 0.5, 0.6, 0.7]))
        self.assertFalse(gate.speech([]))

    def test_unicode(self):
        self.assertEqual(bench.norm("MỞ,   Code!"), "mở code")
        self.assertEqual(bench.norm("a\u0301"), "á")
        self.assertEqual(bench.distance("mở", "mo"), 1)

    def test_mixed(self):
        row = ["vi:Mở", "en:Visual Studio Code", "vi:rồi", "en:review"]
        self.assertEqual(bench.score(row, "Mo Visual Studio Code rồi reviews"),
                         (2, 6, 1, 5, 1, 2))
        self.assertEqual(bench.score(row, "")[:4], (6, 6, 5, 5))

    def test_percentile(self):
        self.assertEqual(bench.p95(range(1, 21)), 19)
        self.assertEqual(bench.p95([3, 1, 2]), 3)

    def test_decoder_limits(self):
        self.assertEqual(bench.settings("int8-30"), (".int8.onnx", "30"))
        self.assertEqual(bench.settings("onnx"), (".onnx", None))
        with self.assertRaises(ValueError):
            bench.settings("unknown")

    def test_rejected_speech_counts_as_deletions(self):
        import compare
        row = ["vi:mua", "en:tea"]
        actual = {"ms": 12, "counts": [0, 2, 0, 3, 1, 1, 0, 6]}
        self.assertEqual(compare.gated(row, actual, {"accepted": False, "ms": 2}),
                         {"ms": 2, "counts": [2, 2, 3, 3, 0, 1, 6, 6]})
        self.assertEqual(compare.gated(row, actual, {"accepted": True, "ms": 2})["ms"], 14)
        self.assertEqual(actual["ms"], 12)

    def test_stress_audio(self):
        import stress
        import numpy as np
        audio = np.tile(np.array([0.2, -0.2], dtype=np.float32), 8000)
        quiet, noisy = stress.variants(audio, 141)
        self.assertAlmostEqual(float(max(quiet)), 0.002, places=6)
        self.assertAlmostEqual(float(np.mean(audio**2) / np.mean((noisy-audio)**2)), 10, places=4)
        np.testing.assert_array_equal(noisy, stress.variants(audio, 141)[1])
