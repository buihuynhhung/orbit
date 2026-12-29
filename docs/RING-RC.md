# Orbit Ring-first 2.0.0-rc.1 · Windows x64

**NO-GO cho phát hành.** Henry đã thử nhanh Phase 1.1, 2, 3 và RC Phase 4 trên Windows. Ma trận native đầy đủ và p95 hotkey-to-visible vẫn NOT RUN. Mã ứng dụng từ `60a86f1..8ca804f`. Phase 4 chỉ thêm tài liệu và công cụ kiểm thử. Phiên bản trong app và installer vẫn là 1.9.6 vì [script phát hành](../scripts/set_version.py) chỉ nhận ba số. Dùng ZIP và SHA-256 để phân biệt bản thử.

## Changelog

- Bôi đen và nhấn Ctrl+Alt+Space để gọi AI ngay tại con trỏ. Cài mới mặc định tắt linh vật. Giữ tùy chọn đã lưu, Chat, giọng nói và Computer Use thử nghiệm.
- Smart Ring bật theo lựa chọn, gợi ý cục bộ trong bốn kiểu menu. Ask và Write chỉ lấy văn bản tham chiếu khi người dùng chọn.
- Thẻ kết quả hỗ trợ Refine và duyệt một lần khi đổi model, nhà cung cấp hoặc endpoint. Ctrl+Alt+V chỉ dành cho phép biến đổi có thể xác nhận vùng chọn gốc. Hoãn Undo vì chưa xác minh được vùng sau khi dán.

**Bằng chứng tự động Windows x64.** fmt và Clippy qua, Cargo cảnh báo orbit-core không dùng trên bản dựng Windows của orbit-linux. Rust offline locked qua 611, bỏ qua 4 theo mặc định (đo nội bộ, Whisper, AppsFolder, cửa sổ thử), lọc 2 probe chụp màn hình và đọc ứng dụng foreground. Node qua 156, kiểm thử workflow qua 15. Build release app và setup thành công. Đã đối chiếu EXE nhúng và ZIP, thử hai mock bằng HTTP loopback. Chưa chạy ứng dụng hoặc installer trên desktop.

## Chuẩn bị một lần

Dùng máy ảo hoặc tài khoản Windows dùng một lần, chặn kết nối ngoài loopback, không đăng nhập dịch vụ, không có khóa thật. Không dùng riêng ORBIT_RS_DATA để cách ly. Từ thư mục gốc chạy mỗi dòng trong một terminal riêng, dừng bằng Ctrl+C sau khi thử.

```powershell
python -I scripts/mock_openai_server.py 18080
python -I scripts/mock_openai_server.py 18081 --slow
```

Đối chiếu Get-FileHash với tệp .zip.sha256 bên cạnh ZIP. Giải nén Orbit-Ring-first-Phase-4-RC-Portable.zip vào thư mục mới, giữ portable.txt cạnh orbit.exe và chạy EXE. Đặt Custom URL A là `http://127.0.0.1:18080/v1`, B dùng cổng 18081. Chọn mock/fast-model, để trống khóa. GET models không tính là gửi nội dung. Mỗi POST chat đã duyệt trả `Mock server says OK.` B dừng 3 giây sau đoạn đầu khi stream. Chỉ ghi số POST, kết quả, cấu hình màn hình và thời gian. Không lưu nội dung, ảnh, clipboard hay khóa.

## Bốn lượt ưu tiên

Đánh dấu PASS hoặc FAIL từng trường hợp. Ghi riêng trường hợp không hỗ trợ. Không tính từ chối an toàn là thành công của thao tác thay thế.

| Lượt | Thao tác | Kết quả mong đợi | PASS / FAIL |
|---|---|---|---|
| 1 | Notepad và Word, chọn `Teh demo`, clipboard giả `KEEP`. Mở Ring, Esc, mở lại, Fix qua A. Thử Ctrl+Alt+C và Ctrl+Alt+V ở hai lượt khác nhau. | Menu giữ focus và vùng chọn. Esc đóng đúng lớp. Copy lấy kết quả. Chỉ Replace chủ động mới thay vùng đủ điều kiện và khôi phục KEEP. | NOT RUN |
| 1 | Lặp lại trong VS Code và Edge/Chrome với trang HTML cục bộ bên dưới. Đổi cửa sổ, ô giống nhau, vùng chọn hoặc copy mới lúc capture và trước Replace. | Không dán nhầm, không ghi đè bản copy mới khi phục hồi. Password không cung cấp chữ, không POST từ vùng bảo vệ. Chỉ đọc không cho Replace. | NOT RUN |
| 2 | So sánh cài mới và bản sao fixture 1.9.6 với linh vật bật/tắt, hotkey riêng, hai profile và app không khớp. Bật Smart Ring, thử Ring/Stack/Arc/Dock, More/Back, phím số, mũi tên, Enter, chuột và cuộn. | Smart mặc định tắt. Giữ ưu tiên profile, mục ẩn, thứ tự custom và menu con. Không đảo sau tương tác. Chat và voice còn dùng được với mock phù hợp, CU không tự bật. | NOT RUN |
| 2 | Ask, Write và OCR trên chữ giả, thử bỏ/chọn tham chiếu và xem trước bằng Ctrl+Enter. | Không tự nhập tham chiếu. Chỉ Copy, Ctrl+Alt+V không dán. Hủy picker không để lại kết quả. | NOT RUN |
| 3 | Sau Fix ở A, Ctrl+Alt+F hoặc preset. Đổi riêng sang mock/smart-model rồi đổi A sang B. Với mỗi thay đổi, từ chối rồi tạo lại cùng tình huống và Send. Thử bỏ câu trả lời trước. | Xem lại đúng model, đích và phần gửi. Từ chối không thêm POST. Send thêm đúng một POST tại đích mới. Không ghi nhớ duyệt chuyển đích. Kiểm tra nội dung HTTP bằng fixture Rust ring_followup_transfer_reviews_exact_input_and_never_reuses_consent. | NOT RUN |
| 3 | Esc khi đang đọc, duyệt và khi B vừa stream. Mở lại ngay, đợi hơn 3 giây. | Không gửi sau khi từ chối, không có kết quả muộn, thay thế hay Copy của lượt cũ. | NOT RUN |
| 4 | Hai màn hình 100% và 150%, sát mép và sau khi đổi màn hình. Đo theo quy trình dưới. | Menu trong vùng hiển thị, trỏ đúng mục, không mất focus. Mỗi cấu hình đạt p95 ≤ 150 ms. | NOT RUN |

Lưu dòng sau vào tệp .html cục bộ trong máy thử, tắt autofill. Chỉ gõ mật khẩu giả.

```html
<input value="demo@example.invalid"><input value="demo@example.invalid"><input type="password"><input readonly value="Teh demo">
```

## Đo phím đến hình ảnh thực

Dùng bản release đã chạy, Notepad với vùng chọn giả cố định, giữ Ctrl+Alt. Dùng camera ngoài ≥240 fps ở tốc độ thật, chỉ quan sát đèn báo tiếp điểm Space đồng bộ phần cứng và vùng menu trống nội dung. Không ghi màn hình vào log. Thiếu tín hiệu phím đồng bộ thì ghi NOT RUN. Mốc bắt đầu là khung đèn sáng đầu tiên, kết thúc là khung đầu thấy các mục Ring trên màn hình. Không dùng thời điểm gọi show(), first render, benchmark bộ nhớ hoặc lúc AI trả lời.

Mở và Esc 5 lần làm nóng, sau đó 40 lần liên tiếp, nghỉ 1 giây sau mỗi Esc. Không chọn action, không đợi AI. Mỗi dòng trong frames.txt là chỉ số khung cuối trừ khung đầu. Nếu sau 1 giây không hiện thì đánh FAIL, không bỏ mẫu. Tách từng cấu hình màn hình và Smart bật/tắt. Ghi Hz, DPI, fps và phiên bản Windows. Thay 240 bằng fps thực.

```powershell
Get-Content frames.txt | node scripts/ring-latency.cjs 240
```

Đầu ra gồm n=40, p95 (mẫu thứ 38 sau sắp xếp), sai số lượng tử ±1 khung, max và kết luận. PASS khi cận trên ≤150 ms. Nếu khoảng cắt ngưỡng, INCONCLUSIVE cần đo lại ở fps cao hơn. Đây là phép đo quang học gồm cả độ trễ màn hình.

**Tiêu chí thao tác, chưa đo.** Cùng đoạn đã chọn, chatbot đã mở và cùng yêu cầu Fix, tính mỗi tổ hợp phím, chuyển app, click hoặc nhập một chỉ dẫn là một bước. Đến khi thấy kết quả, Orbit dự kiến 2 bước (mở, chọn), chatbot 5 (copy, chuyển app, dán, nhập yêu cầu, gửi). Để thay tại nguồn cộng 1 bước Orbit hoặc 3 bước chatbot (copy, quay lại, dán). Tính thêm mọi bước duyệt thực tế. Mục tiêu ít bước hơn và không chuyển cửa sổ với Orbit. Ghi riêng luồng chỉ Copy.

## Quyết định phát hành và quay lui

- [ ] Hoàn tất ma trận, thử nâng cấp, installer trong máy dùng một lần, Linux X11 và GNOME Wayland, kiểm tra quyền, bàn phím và RTL. Chặn phát hành nếu còn rủi ro bảo mật, hồi quy hoặc thiếu bằng chứng. Cập nhật [parity](../documentation/02-feature-parity-spec.md).
- [ ] Sau khi Henry cho phép, chạy [release workflow](../.github/workflows/release.yml) trên đúng commit với dry_run=true và bump=major. Kiểm tra đầu ra đúng 2.0.0, đủ gói và checksum, bỏ qua publish. Kiểm tra lại tag mới nhất.
- [ ] Henry duyệt PR và merge sau khi CI qua. Push và PR chỉ chạy CI, workflow phát hành chỉ nhận workflow_dispatch. Chạy lại dry-run trên main sau merge, xác nhận SHA, 12 tệp và SHA256SUMS theo [hướng dẫn](DEVELOPMENT.md).
- [ ] Chỉ sau phê duyệt phát hành riêng, chọn main, bump=major, expected_sha là SHA đầy đủ đã chạy thử, dry_run=false. Nếu main, tag nền v1.9.6 hoặc đích 2.0.0 thay đổi, dừng để rà soát. Kiểm tra tag, bản tải và hash. Giữ UPDATES_ENABLED=false.
- [ ] Nếu lỗi, dừng phân phối, thoát app, khôi phục bản ổn định và bản sao dữ liệu trước nâng cấp theo cặp. Với portable thử nghiệm, mở lại thư mục cũ nguyên vẹn. Nếu đã merge, tạo PR revert giữ nguyên chốt phát hành thủ công, kiểm thử lại. Nếu đã có tag, [khôi phục từ đúng run](DEVELOPMENT.md#recovery-if-the-tag-exists-without-a-release), không ghi đè tag.
