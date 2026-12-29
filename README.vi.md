<p align="center">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="media/readme/banner-still.png">
    <img src="media/readme/banner.webp" width="100%" alt="Orbit: AI at your cursor. The headline is selected, Orbit's ring opens at the pointer, and the text is translated, then a typo is fixed.">
  </picture>
</p>

<h1 align="center">Orbit Companion</h1>

<p align="center">Phát triển từ <a href="https://github.com/Yasine8710/orbit">Orbit của Yasine8710</a>. Trang giới thiệu và hướng dẫn sử dụng: <a href="https://orbitcompanion.vercel.app/">orbitcompanion.vercel.app</a>.</p>

<p align="center">
  <a href="https://github.com/buihuynhhung/orbit/releases/tag/v1.9.3">1.9.3 · MCP trong Chat</a> · <a href="https://orbitcompanion.vercel.app/huong-dan/#mcp-tools">Bật MCP và chọn máy chủ</a>
</p>

<p align="center">
  <a href="../../releases/latest/download/Orbit-Companion-Setup.exe"><picture><source media="(prefers-color-scheme: dark)" srcset="media/readme/download-dark.png"><img src="media/readme/download-light.png" height="68" alt="Tải Orbit Companion cho Windows"></picture></a>
</p>

<p align="center">
  <a href="../../releases/latest"><img src="https://img.shields.io/github/v/release/buihuynhhung/orbit?style=flat-square&label=release" alt="Latest release"></a>
  <a href="../../actions/workflows/windows.yml"><img src="https://img.shields.io/github/actions/workflow/status/buihuynhhung/orbit/windows.yml?branch=main&style=flat-square&label=windows" alt="Windows build"></a>
  <a href="../../actions/workflows/linux.yml"><img src="https://img.shields.io/github/actions/workflow/status/buihuynhhung/orbit/linux.yml?branch=main&style=flat-square&label=linux" alt="Linux build"></a>
  <a href="../../releases"><img src="https://img.shields.io/github/downloads/buihuynhhung/orbit/total?style=flat-square&label=downloads" alt="Downloads"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%2B%20%7C%20Linux-informational?style=flat-square" alt="Windows 10 or newer, Linux">
  <img src="https://img.shields.io/badge/built%20with-Rust-b7410e?style=flat-square" alt="Built with Rust">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/buihuynhhung/orbit?style=flat-square" alt="MIT license"></a>
</p>

<p align="center"><a href="README.md">English</a> · <b>Tiếng Việt</b> · <a href="README.tr.md">Türkçe</a></p>

### AI ngay tại con trỏ

**Ring-first 2.0 · bản thử nội bộ.** Bạn có thể bật Smart Ring, chỉnh câu trả lời tại chỗ và xem lại nội dung trước khi gửi sang mô hình hoặc đích khác. Linh vật mặc định tắt khi cài mới. Chat và giọng nói vẫn có sẵn. Computer Use đang thử nghiệm. [Thay đổi và cách nghiệm thu trên Windows](docs/RING-RC.md).

Bôi đen đoạn chữ ngay tại chỗ, bấm <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Space</kbd> rồi chọn việc cần làm. Câu trả lời hiện ngay cạnh con trỏ. Orbit Companion (gọi tắt Orbit) chạy trong trình duyệt, email, tài liệu, gần như mọi nơi bạn bôi đen được chữ. Đây là ứng dụng gốc nhỏ gọn viết bằng Rust, miễn phí, không cần tài khoản, và dùng AI bạn chọn: Gemini, OpenAI, Anthropic, Ollama chạy ngay trên máy, hoặc bất kỳ máy chủ nào tương thích OpenAI.

<a href="https://orbitcompanion.vercel.app/#orbit"><img src="media/orbit-demo.gif" width="100%" alt="Orbit khi dùng: bôi đen chữ, vòng menu mở ra và câu trả lời hiện bên cạnh"></a>

> [!NOTE]
> Orbit Companion phát triển từ [Orbit của Yasine8710](https://github.com/Yasine8710/orbit), là bản fork của repo đó. Bản fork giữ đủ mọi tính năng gốc và thêm nhân vật đồng hành nhìn được cửa sổ bạn đang hỏi, gửi ảnh màn hình trong chat và vài thay đổi an toàn, xem ở [Bản fork thêm gì](#bản-fork-thêm-gì). Bộ cài ở đây do GitHub Actions build từ chính mã nguồn này.

**Mục lục:** [Tính năng](#một-câu-năm-kết-quả) · [Bản fork thêm gì](#bản-fork-thêm-gì) · [Cài đặt](#cài-đặt) · [Phím tắt](#phím-tắt) · [Quyền riêng tư](#dữ-liệu-nào-rời-khỏi-máy) · [Phát hành](#phát-hành-và-phiên-bản) · [Tự build](#tự-build-từ-mã-nguồn) · [Hỏi đáp](#hỏi-đáp)

## Một câu, năm kết quả

Giả sử bạn bôi đen câu này, có cả lỗi chính tả:

> The first models will be avialable in stores befor the end of the year.

| | Chọn | Và nhận được kiểu như |
|:-:|---|---|
| <img src="media/readme/icon-fix.svg" width="22" alt=""> | **Fix** (sửa lỗi) | The first models will be available in stores before the end of the year. |
| <img src="media/readme/icon-translate.svg" width="22" alt=""> | **Translate** (dịch) | Những mẫu đầu tiên sẽ có mặt tại cửa hàng trước cuối năm nay. |
| <img src="media/readme/icon-rewrite.svg" width="22" alt=""> | **Rewrite** (viết lại) | The first models will reach stores before year-end. |
| <img src="media/readme/icon-simplify.svg" width="22" alt=""> | **Simplify** (đơn giản hóa) | You can buy the first models this year. |
| <img src="media/readme/icon-explain.svg" width="22" alt=""> | **Explain** (giải thích) | Câu này báo ngày ra mắt: cửa hàng sẽ bắt đầu bán những mẫu đầu tiên trước tháng Giêng. |

Trên Windows, **Ctrl+Alt+V** chỉ thay văn bản khi Orbit còn xác minh được đúng ô nhập và vùng chọn ban đầu. Hãy xem phím tắt trên thẻ kết quả. Với kết quả khác, dùng **Ctrl+Alt+C** để sao chép.

Ngoài ra còn <img src="media/readme/icon-summarize.svg" width="18" alt=""> **Summarize** (tóm tắt), <img src="media/readme/icon-synonyms.svg" width="18" alt=""> **Synonyms** (từ đồng nghĩa) và <img src="media/readme/icon-examples.svg" width="18" alt=""> **Examples** (ví dụ), và bạn tự thêm được bốn hành động riêng.

## Khi không có gì để bôi đen

**Chữ trong ảnh hoặc video.** Chọn <img src="media/readme/icon-ocr.svg" width="18" alt=""> **Screen text** trong vòng menu rồi kéo khung quanh dòng chữ, Orbit sẽ đọc giúp bạn. <img src="media/readme/icon-screenshot.svg" width="18" alt=""> **Screenshot** thì copy vùng đó dưới dạng ảnh.

<img src="media/screenshots/ocr-drag.webp" width="100%" alt="Kéo khung quanh một tiêu đề trên màn hình">

**Chỉ muốn hỏi.** Bấm <kbd>Alt</kbd> <kbd>Q</kbd> để mở chat.

<picture><source media="(prefers-color-scheme: dark)" srcset="media/readme/chat-dark.png"><img src="media/readme/chat-light.png" width="100%" alt="Cửa sổ chat của Orbit đang trả lời một câu hỏi"></picture>

## Bản fork thêm gì

### Menu riêng cho từng ứng dụng · [1.1.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.1.0)

Cùng bấm **Ctrl+Alt+Space**, bạn có thể đặt **Explain** ở đầu menu khi viết code và **Translate** ở đầu menu khi nhắn tin.

1. Vào **Settings → Profiles**, bật **Smart Context Profiles**. Tính năng này mặc định tắt.
2. Chọn **New profile** để tạo từ đầu hoặc dùng mẫu **Coding**, **Writing** hay **Messaging**. Mỗi mẫu ban đầu chưa gắn với ứng dụng nào. Chọn ứng dụng đang chạy hoặc nhập tên chương trình.
3. Chọn tối đa 12 thao tác. Kéo thả hoặc dùng **Alt+↑** và **Alt+↓** để đổi thứ tự. Bấm **Save** để áp dụng từ lần mở menu tiếp theo hoặc **Cancel** để bỏ thay đổi.

Orbit nhận diện ứng dụng ngay trên máy. Nếu không có hồ sơ phù hợp, Orbit dùng menu chung. Việc chọn hồ sơ không gửi tên chương trình hay tiêu đề cửa sổ cho AI. Bạn có thể bật chia sẻ ngữ cảnh riêng. Khi bạn chọn thao tác mở trang web, chạy chương trình hoặc dùng phím tắt, Orbit thực hiện ngay. [Xem hướng dẫn](https://orbitcompanion.vercel.app/huong-dan/#profiles).

Bật **Smart Ring** cạnh mục chọn kiểu menu trong Cài đặt, rồi nhấn **Ctrl+Alt+Space**. Trang đầu có tối đa bốn tác vụ. Chọn **More** để xem thêm hoặc **Back** để quay lại. **Ask** mở ô đặt câu hỏi, **Write** mở ô yêu cầu soạn văn bản. Orbit chỉ dùng phần bạn nhập, trừ khi bạn đánh dấu dùng thêm vùng chọn hoặc chữ OCR. Nhấn **Ctrl+Enter** để gửi hoặc **Esc** để hủy.

### Nhân vật đồng hành trên màn hình

Khi mới cài, hãy chọn văn bản rồi nhấn **Ctrl+Alt+Space** để mở Ring ngay tại con trỏ. Nhân vật mặc định được ẩn. Bạn có thể bật trong Cài đặt hoặc từ khay hệ thống. Khi cập nhật, Orbit giữ lựa chọn bạn đã lưu.

Một nhân vật nhỏ (robot, mèo, cô gái hoặc ảnh của riêng bạn) ngồi ở góc màn hình. Bấm vào nó, khung chat mở ngay phía trên mà không giành focus của ứng dụng bạn đang dùng. Nó cười khi trả lời xong, buồn khi gặp lỗi, ngủ gật sau 5 phút và chào theo giờ trong ngày. Bấm đúp mở cửa sổ chat đầy đủ, kéo để di chuyển, chuột phải để ẩn.

<img src="media/readme/companion-moods.png" width="100%" alt="Nhân vật chào Good morning dưới dạng robot và cô gái, cùng các trạng thái vui, buồn và ngủ">

### Hỏi về cửa sổ bạn đang mở

Bật *Let the companion see the window* trong **Settings > General**, mục Companion (tắt sẵn, Orbit hỏi lại trước khi bật). Nếu bạn không loại trừ ứng dụng hoặc bỏ ảnh khi xem trước, câu hỏi trong khung chat của nhân vật có thể kèm ảnh cửa sổ mà khung chat mở phía trên, và trên Windows kèm cả tên các nút, link và chữ Orbit đọc được trong cửa sổ đó qua UI Automation. Nhân vật trả lời theo đúng những gì đang có trên màn hình, gọi tên nút đúng như chữ ghi trên đó.

| Bạn hỏi | Nhân vật |
|---|---|
| "Bấm cái nào để ra quản lý user?" ở Control Panel | Nói tên nút và vẽ khung cam quanh nút đó vài giây. Nút **Show me where** vẽ lại khung. Nó không bao giờ tự bấm. |
| "Bạn A hỏi vậy nên trả lời thế nào?" trong nhóm Zalo | Viết sẵn câu trả lời và hiện nút **Insert into Zalo** để dán vào ô nhập tin. Orbit không bao giờ bấm Enter, bạn đọc lại rồi tự gửi. |
| "Lỗi này nghĩa là gì?" trên ứng dụng bất kỳ | Đọc thông báo trong cửa sổ và giải thích, bạn không cần tự chụp màn hình. |

Bấm <kbd>Alt</kbd> <kbd>Shift</kbd> <kbd>Space</kbd> để mở khung chat ngay trên ứng dụng phía trước, con trỏ nằm sẵn trong ô nhập; bấm lần nữa để đóng. Đổi phím khác trong **Settings > General**.

Chip *Looking at Zalo* trong khung chat cho biết nó đang nhìn cửa sổ nào; bấm × để không gửi ảnh và chữ cho tới lần mở khung chat sau. Không gửi gì khi ô mật khẩu đang được chọn, Orbit không bao giờ đọc ô mật khẩu hay nội dung bạn gõ trong ô nhập, và ảnh không bao giờ được lưu lại. Trên Linux nhân vật chỉ nhận ảnh, nên khung cam dựa vào vị trí nút mà model đọc được trong ảnh.

### Gõ lệnh và mở link giúp bạn

Đang mở cửa sổ dòng lệnh mà hỏi khung chat một lệnh, nó sẽ hiện nút **Type into Command Prompt**. Orbit gõ lệnh vào cửa sổ đó và không bao giờ bấm Enter, trừ khi bạn bật *Run commands without asking*; lệnh nguy hiểm (xóa, format, registry, tắt máy, pipe…) luôn chờ bạn bấm. Câu trả lời có link sẽ có nút **Open in** trình duyệt.

<img src="media/readme/companion-type-into.png" width="100%" alt="Khung chat của nhân vật trả lời bằng lệnh cleanmgr kèm nút Type into Command Prompt, giao diện sáng và tối">

### Cũng mới

| Tính năng | Làm gì |
|---|---|
| **Show my screen** | Nút trong chat đính ảnh màn hình vào tin nhắn kế tiếp, gỡ được trước khi gửi. |
| **Share what I am working in** | Tắt sẵn. Khi bật, tên ứng dụng và tiêu đề cửa sổ phía trước có thể được gửi kèm, trừ khi bạn loại trừ ứng dụng hoặc bỏ chọn thông tin này khi xem trước. |
| **Do it** | Bạn có thể mở một ứng dụng ngay cả khi tắt điều khiển máy tính. Với tác vụ nhiều bước, vào **Settings → Voice**, bật **Computer control**, chọn **Control model** rồi xem kế hoạch trước khi cho Orbit thao tác. |
| **Tự hỏi lại khi model bận** | Khi nhà cung cấp quá tải (503 và tương tự), Orbit hỏi lại sau 2 giây và 5 giây rồi báo rõ là model đang bận. |
| **MCP trong Chat** | Kết nối máy chủ và cấp quyền cho công cụ trong **Settings → MCP**. Khi **MCP OFF**, Orbit chỉ gửi tin nhắn. Bấm **MCP** để bật chế độ AI tự chọn công cụ. Gõ @ ở đầu tin nhắn để chọn máy chủ cho lượt này. Nếu máy chủ có tên Composio, hãy thử `@composio tìm thư chưa đọc`. Mô hình nhận mô tả và kết quả công cụ. Kiểm tra đích và tham số trước khi duyệt. |
| **Không tự cập nhật ngầm** | Bộ cài bản gốc chưa ký số và cài im lặng, nên ở đây tắt kiểm tra cập nhật. Bạn tự cài từng bản phát hành. |

Danh sách đầy đủ kèm lý do có trong [documentation/01-vision-and-scope.md](documentation/01-vision-and-scope.md) (mục 1.5) và [parity spec](documentation/02-feature-parity-spec.md) (FK-01 đến FK-10).

## Cài đặt

### Windows 10 hoặc 11

Nếu Orbit báo thiếu MSVCP140.dll, VCRUNTIME140.dll hoặc VCRUNTIME140_1.dll, hãy cài [Microsoft Visual C++ Redistributable (x64)](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist?view=msvc-170) mới nhất rồi mở lại Orbit. Cả bản cài đặt và bản portable đều cần thư viện này.

1. **[Tải Orbit Companion](../../releases/latest/download/Orbit-Companion-Setup.exe)** rồi mở file. Dưới 8 MB.
2. Nếu Windows báo "Windows protected your PC", bấm **More info**, rồi **Run anyway**. Bộ cài chưa được ký số.
3. Bấm đúp biểu tượng Orbit cạnh đồng hồ, mở **AI provider** và kết nối một AI:

| | Cần gì | Chi phí |
|---|---|---|
| **Gemini**, **OpenAI** hoặc **Anthropic** | API key lấy từ trang của họ | Có thể tính phí theo mức dùng |
| **Ollama** | Cài Ollama trên máy, không cần key | Miễn phí, chạy offline |
| **Custom** | Địa chỉ máy chủ tương thích OpenAI bất kỳ, như LM Studio hay OpenRouter | Tùy máy chủ |

Không muốn cài? Tải `Orbit-Companion-Portable-<phiên bản>.zip` ở [bản phát hành mới nhất](../../releases/latest), giải nén ở đâu cũng được rồi chạy `orbit.exe`. Cài đặt, lịch sử và key nằm trong thư mục `data` ngay cạnh đó.

### Linux

Ubuntu 22.04 trở lên, Debian 12, Linux Mint 21, Fedora 40, và các bản khác qua AppImage. Tải `.deb`, `.rpm`, AppImage hoặc `.tar.gz` ở [bản phát hành mới nhất](../../releases/latest), cho x86_64 hoặc aarch64. Điều khiển máy tính chạy trên X11 và GNOME Wayland.

## Phím tắt

| Phím | Tác dụng |
|---|---|
| <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Space</kbd> | Mở vòng menu trên đoạn chữ đã bôi đen |
| <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>V</kbd> | Thay vùng chọn đã xác minh khi thẻ hiện phím tắt (Windows) |
| <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>C</kbd> | Copy câu trả lời |
| <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>F</kbd> | Hỏi tiếp |
| <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>T</kbd> | Dịch và đọc to |
| <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>R</kbd> | Đọc to đoạn đã chọn |
| <kbd>Alt</kbd> <kbd>Q</kbd> | Mở chat |
| <kbd>Alt</kbd> <kbd>Shift</kbd> <kbd>Space</kbd> | Mở hoặc đóng khung chat của nhân vật (khi nhân vật đang bật) |
| <kbd>Esc</kbd> | Đóng |

Đổi được trong Settings.

## Dữ liệu nào rời khỏi máy

**Settings → Privacy** áp dụng cho tác vụ văn bản, câu hỏi tiếp theo, Chat và Companion. **Ask when needed** (mặc định) chỉ hỏi lần đầu với mỗi máy chủ và cổng ngoài máy tính của bạn, kể cả trong mạng LAN. **Always ask** cho xem trước mỗi yêu cầu. **Always accept** gửi ngay cả khi gặp máy chủ mới và không lưu thêm quyền. Chế độ cũ **Remote requests only** chuyển thành **Always ask** khi nâng cấp. Nhấn **Ctrl+Enter** để xem trước một lần. Orbit vẫn hỏi trước khi chuyển lịch sử trò chuyện sang nơi nhận khác. Vào **Advanced settings** để quản lý chia sẻ, loại trừ ứng dụng hoặc thu hồi quyền.

**Voice Companion · [1.6.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.6.0)** — Trong bảng Companion, chọn **Voice**, xem nơi nhận âm thanh, nội dung trò chuyện và câu trả lời rồi chọn **Single turn** hoặc **Continuous**. Ngừng nói nửa giây để kết thúc câu hỏi. **Interrupt** ngắt câu trả lời rồi mới mở lại mic. **Mute** giữ mic tắt đến khi bạn bật lại. Chọn **End**, nhấn Esc hoặc đóng bảng để kết thúc phiên. Orbit không chia sẻ cửa sổ hay lưu phiên thoại vào lịch sử chat. Để dùng ngoại tuyến, chọn nhận diện cục bộ, máy chủ chat cục bộ và giọng hệ thống ngoại tuyến.

**Smarter Computer Use · [1.7.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.7.0)** — Điều khiển máy tính ưu tiên Windows UI Automation và Linux AT-SPI thay vì chụp màn hình, kiểm tra mục tiêu bị dời và xác minh kết quả sau mỗi bước (không đọc mật khẩu hay làm lộ nội dung ô nhập), tôn trọng danh sách ứng dụng loại trừ trong Privacy, không âm thầm lặp lại tác dụng phụ đã xác nhận, và hỗ trợ Tạm dừng/Tiếp tục (`Ctrl+Alt+P`), xác nhận lại khi đổi cửa sổ và Hủy trên thẻ tiến trình không chiếm focus.

**Offline Voice · 1.5.0 (Nhận diện giọng nói offline & giọng đọc).** Trong **Settings → Voice**, nhận diện giọng nói được tách riêng khỏi xử lý câu trả lời và đọc to. Nhận diện cục bộ dùng `whisper.cpp` với gói `whisper-small-q5-1` (`ggml-small-q5_1.bin`, `181.3 MiB`, MIT), kiểm tra SHA-256 trên bộ nhớ hai khe cùng các nút **Download**, **Cancel**, **Retry**, **Select** và **Remove**. Mở Settings không tự tải model và không bao giờ tự chuyển sang đám mây khi đã chọn Local hoặc thiếu model. Phần đọc to chỉ liệt kê giọng hệ thống được đánh dấu là cục bộ (`localService === true`) cùng Gemini, OpenAI, ElevenLabs, Fish Audio và VieNeu, lưu riêng ID giọng và API key mã hóa (DPAPI/Secret Service) cho từng nhà cung cấp. Danh sách giọng đám mây chỉ tải khi bạn bấm làm mới; **Translate and read** xin phép riêng cho bước dịch, và nghe thử hay đọc trả lời bằng giọng đám mây luôn hiện lời nhắc chấp thuận nêu rõ nhà cung cấp, phạm vi văn bản và chi phí có thể phát sinh. Trên Linux, Orbit coi các giọng Speech Dispatcher là giọng cục bộ. Trước khi đọc văn bản nhạy cảm, hãy kiểm tra xem bộ tổng hợp giọng nói đã cấu hình có hoạt động ngoại tuyến không.

**Conversation History · [1.4.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.4.0) (Lịch sử hội thoại & Chat tạm thời).** Lưu cục bộ nội dung văn bản Chat theo cơ chế tự chọn (mặc định tắt cho cả cài mới và nâng cấp), tách biệt hoàn toàn với lịch sử tác vụ (`chat-history.json`, ghi nguyên tử, quyền `0o600` trên Linux). Bật **Save chat conversations** trong **Settings → History** để tìm kiếm, mở lại, đổi tên, ghim và xóa hội thoại ngay trong ngăn **History** của cửa sổ Chat, với thời hạn lưu tùy chọn (7, 30, 90 ngày hoặc giữ tới khi xóa; hội thoại đã ghim không bị tự xóa). Bật lịch sử không lưu hồi tố cuộc trò chuyện đang mở trước đó, và chế độ **Temporary** luôn bỏ qua lưu trữ kể cả khi lịch sử đang bật. Tệp đính kèm thô, ảnh chụp màn hình, âm thanh micro, API key và đường dẫn riêng tư của Custom URL không bao giờ được lưu xuống đĩa. Mở lại hội thoại đã lưu không gửi yêu cầu mạng; tiếp tục trên nơi nhận khác tuân thủ đầy đủ cảnh báo cục bộ→từ xa, ngữ cảnh rỗng mặc định và xem trước chuyển tiếp một lần của 1.3.0.

**Model Freedom · [1.3.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.3.0) (AI Model Switcher).** Chọn nhanh nhà cung cấp và model đã cấu hình ngay trên thanh tiêu đề cửa sổ Chat mà không làm thay đổi cài đặt toàn cục hay cấu hình riêng của từng tác vụ. Mở danh sách model chỉ đọc cấu hình trên máy; chỉ khi bạn bấm **Refresh models** Orbit mới truy vấn Ollama hoặc máy chủ Custom và không tự tải model. Khi đổi nơi nhận, Orbit cảnh báo nếu chuyển từ máy cục bộ sang máy chủ từ xa, mặc định bắt đầu với ngữ cảnh rỗng (giữ lại tin nhắn cũ, tệp đính kèm và ngữ cảnh ứng dụng), tách biệt lịch sử theo từng nơi nhận và yêu cầu xem trước một lần trước khi chuyển tin nhắn hoặc tệp qua nơi nhận mới. Lựa chọn model chỉ lưu trong bộ nhớ cho phiên Chat hiện tại.

Kiểm tra nơi nhận và model, bỏ chọn thông tin tùy chọn hoặc tệp đính kèm rồi chọn Send để gửi một lần. Esc hủy yêu cầu. Ứng dụng bị loại trừ sẽ không tự chia sẻ tên, tiêu đề và ảnh cửa sổ với Companion. Văn bản bạn chọn và ảnh toàn màn hình vẫn có thể chứa dữ liệu nhạy cảm. Hãy ẩn cửa sổ riêng tư trước khi dùng Show my screen. Giọng nói và điều khiển máy tính có cơ chế cấp quyền riêng. Hãy dùng URL đích trực tiếp vì Orbit không tự chuyển hướng yêu cầu hoàn thành văn bản.

| Gì | Đi đâu |
|---|---|
| **Đoạn chữ của bạn** | Gửi tới AI bạn chọn, và chỉ khi bạn chọn một hành động. Dùng Ollama thì ở lại trên máy. |
| **API key** | Ở trên máy, được mã hóa. Chỉ gửi tới đúng AI của nó. |
| **Screen text và ảnh chụp** | Ảnh không bao giờ bị gửi đi. Orbit đọc chữ ngay trên máy. |
| **Giọng nói** | Tắt sẵn. **Settings → Voice** tách riêng nhận diện và đọc to. Gemini vẫn là mặc định; chọn **Local (`whisper.cpp`)** chạy gói `ggml-small-q5_1.bin` (`181.3 MiB`, MIT) trên máy sau khi bạn chủ động tải, không tự fallback lên đám mây. Đọc to hỗ trợ giọng hệ thống offline (`localService === true`) và Gemini, OpenAI, ElevenLabs, Fish Audio, VieNeu với ID giọng riêng, key mã hóa và lời nhắc chấp thuận trước khi gửi văn bản ra đám mây. |
| **Điều khiển máy tính** | Thử nghiệm, tắt sẵn. Từ bản 1.8.0, bạn có thể chọn riêng mô hình điều khiển ở **Settings → Voice**. Mặc định là Gemini. Nhà cung cấp đã chọn nhận yêu cầu và khi cần sẽ nhận tên các thành phần giao diện hoặc ảnh màn hình. Custom không nhận ảnh. Ollama chỉ nhận ảnh khi mô hình báo hỗ trợ. |
| **Bạn đang làm gì** | Tắt sẵn. Nếu bật Share what I am working in, tên ứng dụng và tiêu đề cửa sổ phía trước có thể được gửi tới AI nếu bạn không loại trừ ứng dụng hoặc bỏ chọn khi xem trước. |
| **Cửa sổ bạn hỏi nhân vật** | Tắt sẵn. Nếu bật Let the companion see the window, ảnh cửa sổ đó, và trên Windows cả tên nút và chữ đọc được trong đó, có thể được gửi tới AI nếu bạn không loại trừ ứng dụng hoặc bỏ chọn khi xem trước. Không gửi khi ô mật khẩu đang được chọn, không lưu lại. |
| **Màn hình trong chat** | Chỉ khi bạn bấm Show my screen rồi Send. Ảnh gửi tới AI bạn chọn. |
| **Theo dõi** | Không có. Bản fork này không bao giờ kiểm tra cập nhật. |

<details>
<summary>Chi tiết nhỏ hơn</summary>
<br>

- Orbit copy tạm đoạn chữ đã chọn để đọc rồi trả lại clipboard như cũ. Trình quản lý clipboard có thể ghi lại lần copy đó.
- Trước mỗi phiên, bạn có thể xem dịch vụ nào nhận âm thanh để chuyển thành chữ, nhận nội dung trò chuyện để trả lời và nhận câu trả lời để đọc. Dịch vụ đám mây có thể tính phí. Khi đổi nơi nhận, phiên thoại kết thúc.
- Lịch sử tắt sẵn. Nếu bật, kết quả được giữ trên máy 7 ngày.
- Điều khiển máy tính từ chối gõ vào ô mật khẩu.

</details>

## Phát hành và phiên bản

GitHub Actions kiểm thử và đóng gói các thay đổi mã nguồn đủ điều kiện trên `main` cho Windows và Linux. Sau 1.9.0, mỗi lần phát hành tự động sẽ tăng số cuối của phiên bản. Mỗi bản có tệp `SHA256SUMS` và danh sách pull request đã gộp. Nếu chỉ sửa tài liệu hoặc `src/site/`, Orbit sẽ không phát hành bản ứng dụng mới. Để chạy thử, chọn **auto** và giữ dấu chọn **dry_run** trong [workflow release](../../actions/workflows/release.yml). Bạn cũng có thể chọn tăng minor hoặc major theo cách thủ công.

Orbit Companion không tự cập nhật. Để lên bản mới, cài bản mới đè lên bản cũ, hoặc thay `orbit.exe` trong thư mục portable.

Các bản phát hành đến v1.0.19 còn mang tên cũ là Orbit, file `Orbit-RS-Setup.exe`. Cài Orbit Companion đè lên bản cũ sẽ thay đúng chỗ đó: cài đặt, key và lịch sử vẫn giữ nguyên, lối tắt trong Start menu được đổi tên.

## Tự build từ mã nguồn

Cần Rust (stable). Trên Windows dùng toolchain MSVC; trên Ubuntu hoặc Debian cài các thư viện liệt kê trong [CONTRIBUTING](CONTRIBUTING.md#set-up).

```
cd src
cargo test --workspace
cargo build --release -p orbit-app
cargo build --release -p orbit-setup   # bộ cài Windows
```

Bộ cài nằm ở `src/target/release/Orbit-Companion-Setup.exe`. Để tạo bản portable, chạy `python scripts/portable_zip.py` ở thư mục gốc repo sau khi build `orbit-app`. Thư mục [documentation](documentation/) giải thích Orbit hoạt động bên trong thế nào, bắt đầu từ [kiến trúc](documentation/03-architecture.md).

## Hỏi đáp

<details>
<summary><b>Bấm phím tắt mà không có gì xảy ra.</b></summary>
<br>

Bôi đen chữ trước đã. Orbit không đọc được chữ trong ứng dụng chạy quyền administrator.

</details>

<details>
<summary><b>Bấm Insert into mà không thấy gì.</b></summary>
<br>

Bấm lại vào cửa sổ bạn vừa hỏi trước đã: Orbit chỉ dán vào cửa sổ đó khi nó đang ở phía trước, và Windows không cho dán vào ứng dụng chạy quyền administrator.

</details>

<details>
<summary><b>Orbit nói được những ngôn ngữ nào?</b></summary>
<br>

Dịch sang 111 ngôn ngữ. Giao diện có tiếng Anh, Pháp, Tây Ban Nha, Đức, Ả Rập, Ba Tư, Thổ Nhĩ Kỳ và Trung giản thể.

</details>

<details>
<summary><b>Gemini báo "The model is busy right now".</b></summary>
<br>

Model đang quá tải phía Google. Đợi một lát, hoặc chọn model khác trong **AI provider**.

</details>

<details>
<summary><b>Tôi đang dùng Orbit bản gốc. Chuyển sang được không?</b></summary>
<br>

Được. Thoát Orbit cũ rồi chạy bộ cài của bản fork. Hai bản dùng chung thư mục cài đặt, nên key và cài đặt vẫn còn.

</details>

## Đóng góp

Gặp lỗi hay có ý tưởng? [Mở issue](../../issues). Muốn giúp? Đọc [CONTRIBUTING](CONTRIBUTING.md). Mọi pull request đều được GitHub Actions kiểm tra trên Windows và Linux. Phát hiện lỗ hổng bảo mật? Báo riêng theo hướng dẫn trong [SECURITY](.github/SECURITY.md). Mọi người tham gia đều theo [quy tắc ứng xử](.github/CODE_OF_CONDUCT.md).

## Ghi công và giấy phép

Orbit Companion phát triển từ Orbit do [Yasine8710](https://github.com/Yasine8710/orbit) tạo ra, và do [buihuynhhung](https://github.com/buihuynhhung) duy trì. Mã nguồn mở theo [giấy phép MIT](LICENSE).
