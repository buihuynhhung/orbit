"""Whole-clip Silero VAD. Keep both languages and all pauses intact."""
import numpy as np


def speech(probabilities):
    consecutive = 0
    for p in probabilities:
        consecutive = consecutive + 1 if p >= 0.5 else 0
        if consecutive >= 3:
            return True
    return False


def load(path):
    import onnxruntime as ort
    options = ort.SessionOptions()
    options.intra_op_num_threads = 1
    options.inter_op_num_threads = 1
    session = ort.InferenceSession(str(path), options, providers=["CPUExecutionProvider"])

    def frames(audio):
        state = np.zeros((2, 1, 128), dtype=np.float32)
        padded = np.pad(audio, (64, (-len(audio)) % 512))
        for i in range(0, len(audio), 512):
            prob, state = session.run(None, {
                "input": padded[None, i:i+576],
                "sr": np.array(16000, dtype=np.int64),
                "state": state,
            })
            yield float(prob.item())

    return lambda audio: speech(frames(audio))
