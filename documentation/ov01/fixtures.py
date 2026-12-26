"""Generate synthetic controls and stitched code switches locally."""
import hashlib
import json
import sys
from pathlib import Path

import numpy as np
from scipy.io import wavfile
from scipy.signal import resample_poly
from piper_tts import PiperVoice, SynthesisConfig

ROOT = Path("results/tmp/ov01")
ROWS = [
    ["vi:Mở thư mục tải xuống."],
    ["vi:Tắt âm thanh và đóng cửa sổ."],
    ["vi:Hãy kiểm tra lại tài liệu trước khi gửi cho nhóm phát triển vào sáng thứ hai tuần tới."],
    ["en:Open the downloads folder."],
    ["en:Mute the sound and close the window."],
    ["en:Please check the document again before sending it to the development team next Monday morning."],
    ["vi:Mở", "en:Visual Studio Code", "vi:rồi", "en:review pull request", "vi:này."],
    ["en:Open", "vi:thư mục dự án và chạy", "en:unit tests"],
    ["vi:Kiểm tra", "en:API", "vi:trước khi", "en:deploy", "vi:lên máy chủ."],
    ["en:Please check", "vi:bản cập nhật trên", "en:GitHub", "vi:rồi gửi cho tôi."],
]
EXTRA = [
    ["vi:Đặt lịch họp trên", "en:Microsoft Teams", "vi:vào sáng mai."],
    ["en:Save as", "vi:bản nháp rồi đóng", "en:Excel"],
    ["vi:Chuyển sang nhánh", "en:main", "vi:và kiểm tra", "en:build logs"],
    ["en:Download the PDF", "vi:và gửi qua", "en:Slack", "vi:cho cả nhóm."],
    ["vi:Tìm", "en:Bluetooth"],
    ["en:Stop", "vi:ngay."],
    ["vi:Khi cuộc họp kết thúc hãy tổng hợp các ý kiến trong", "en:Google Docs", "vi:rồi tạo", "en:checklist", "vi:cho tuần sau."],
    ["en:Run the test suite", "vi:nếu có lỗi thì mở", "en:terminal", "vi:và kiểm tra lại cấu hình."],
]
PAIRS = [("vi_VN-vais1000-medium", "en_US-lessac-medium"),
         ("vi_VN-vais1000-medium", "en_US-ryan-medium")]


def save(key, row, audio):
    path = ROOT / (key + ".wav")
    wavfile.write(path, 16000, np.clip(audio * 32767, -32768, 32767).astype("<i2"))
    return dict(key=key, row=row, sha256=hashlib.sha256(path.read_bytes()).hexdigest())


def generate(extra=False):
    config = SynthesisConfig(noise_scale=0, noise_w_scale=0)
    pad = np.zeros(3200)
    for i, pair in enumerate(PAIRS):
        voices = {k[:2]: PiperVoice.load(ROOT / (k + ".onnx")) for k in pair}
        for j, row in enumerate(EXTRA if extra else ROWS):
            parts = [pad]
            for segment in row:
                voice = voices[segment[:2]]
                config.length_scale = 1.12 if i and segment.startswith("vi:") else 1.0
                chunks = list(voice.synthesize(segment[3:], config))
                samples = np.concatenate([c.audio_float_array for c in chunks])
                audio = resample_poly(samples, 16000, voice.config.sample_rate)
                peak = np.max(np.abs(audio))
                active = np.flatnonzero(np.abs(audio) > peak * 0.005)
                parts.extend([audio[active[0]:active[-1]+1] * (0.8 / peak), pad[:960]])
            group = "mix" if len(row) > 1 else row[0][:2]
            if extra:
                group = "extra"
            yield save(f"{group}-{i}-{j}", row, np.concatenate(parts + [pad]))
    if extra:
        return
    yield save("silence", [], np.zeros(64000))
    yield save("noise", [], np.random.default_rng(141).normal(0, 0.01, 64000))


if __name__ == "__main__":
    extra = "--extra" in sys.argv
    name = "extra.json" if extra else "manifest.json"
    (ROOT / name).write_text(json.dumps(list(generate(extra)), indent=2), encoding="utf8")
