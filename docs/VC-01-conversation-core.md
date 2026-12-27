# VC-01 — Voice Companion Conversation Core (1.6.0 Pre-development)

> Tài liệu này ghi lại thiết kế ban đầu của phần lõi. Phần tích hợp hiện tại nằm trong [companion_voice.rs](../src/crates/orbit-app/src/companion_voice.rs). Xem [trạng thái kiểm thử](PROJECT_STATUS.md#160-voice-companion) và [kiến trúc](ARCHITECTURE.md#voice-companion) để biết hành vi đã triển khai.

## 1. Mục tiêu và phạm vi

Tài liệu này mô tả nền tảng quản lý hội thoại bằng giọng nói hai chiều cho **Orbit Companion 1.6.0 (Voice Companion)**, được triển khai độc lập trước trong `orbit-core` tại [`src/crates/orbit-core/src/companion/voice_session.rs`](../src/crates/orbit-core/src/companion/voice_session.rs) và export qua `pub mod voice_session;` trong [`src/crates/orbit-core/src/companion.rs`](../src/crates/orbit-core/src/companion.rs).

### Trong phạm vi (VC-01 đến VC-05)

- **VC-01 — Conversation State Machine:** State machine thuần Rust, deterministic, tách biệt trạng thái mong muốn (`ConversationState`) và trạng thái thực tế đã được adapter xác nhận (`AdapterState`), chỉ nhận `Event` và trả về danh sách `Effect`.
- **VC-02 — Session & Turn Management:** Quản lý `SessionId` và `TurnId` tăng đơn điệu không tái sử dụng, kiểm tra đúng phiên/lượt cho mọi callback bất đồng bộ, phân biệt rõ `SingleTurn` và `Continuous` (yêu cầu opt-in tường minh từng phiên).
- **VC-03 — Interrupt, Mute & Cancellation:** Ngắt an toàn khi đang `Processing` hoặc `Speaking`, đảm bảo không mở lại microphone trước khi playback cũ xác nhận đã dừng (`PlaybackStopped`), thao tác dừng idempotent, kết thúc quyền nghe khi ẩn Companion hoặc thu hồi quyền microphone.
- **VC-04 — Synthetic Turn Detection:** Xử lý sự kiện phát hiện giọng nói tổng hợp (`SpeechStarted`, `SpeechEnded`, `SilenceElapsed`, `PlaybackStopped`) với thời gian truyền vào deterministic (không sleep thực, không VAD engine thật).
- **VC-05 — Privacy, Race Conditions & Tests:** 32 unit tests về vòng đời phiên, quyền microphone và xử lý sự kiện đến muộn.

### Ngoài phạm vi (cố ý không triển khai ở giai đoạn này)

- Không chạm tới 1.5.0 Offline Voice (OV-01 đến OV-07), STT/TTS/VAD engine thật, audio capture/playback, network, provider routing, settings persistence, IPC bridge, UI production, i18n, hay `Cargo.toml`/`Cargo.lock`.
- Không chứa `unsafe`, global mutable state, Tokio runtime, hay bất kỳ dữ liệu riêng tư nào (raw audio, transcript, API key).

---

## 2. Mermaid State Diagram

```mermaid
stateDiagram-v2
    [*] --> Idle

    Idle --> Listening : "StartSession (explicit consent)"
    Error --> Listening : "StartSession (explicit consent)"

    Listening --> Processing_Recognizing : "SpeechStarted -> SpeechEnded -> SilenceElapsed >= threshold"
    Listening --> Muted : "Mute"
    Listening --> Idle : "EndSession / CompanionHidden"
    Listening --> Error : "MicrophonePermissionRevoked"

    Muted --> Listening : "Unmute"
    Muted --> Idle : "EndSession / CompanionHidden"
    Muted --> Error : "MicrophonePermissionRevoked"

    Processing_Recognizing --> Processing_AwaitingResponse : "RecognitionCompleted (matching S, T)"
    Processing_Recognizing --> Error : "RecognitionFailed (matching S, T)"
    Processing_Recognizing --> Listening : "Interrupt"
    Processing_Recognizing --> Idle : "EndSession / CompanionHidden"
    Processing_Recognizing --> Error : "MicrophonePermissionRevoked"

    Processing_AwaitingResponse --> Speaking : "ResponseReady (matching S, T)"
    Processing_AwaitingResponse --> Listening : "Interrupt"
    Processing_AwaitingResponse --> Idle : "EndSession / CompanionHidden"
    Processing_AwaitingResponse --> Error : "MicrophonePermissionRevoked"

    Speaking --> Listening : "PlaybackFinished (Continuous, not muted)"
    Speaking --> Muted : "PlaybackFinished (Continuous, muted during turn)"
    Speaking --> Idle : "PlaybackFinished (SingleTurn)"
    Speaking --> Listening : "Interrupt (waits for PlaybackStopped before StartCapture)"
    Speaking --> Error : "PlaybackFailed (matching S, T)"
    Speaking --> Idle : "EndSession / CompanionHidden"
    Speaking --> Error : "MicrophonePermissionRevoked"

    Error --> Listening : "Recover (RecognitionFailed or Continuous PlaybackFailed)"
    Error --> Idle : "Recover (SingleTurn PlaybackFailed) / EndSession / CompanionHidden"
```

> **Lưu ý về tách trạng thái mong muốn vs. trạng thái adapter:** Khi `Interrupt` xảy ra ở `Speaking` (hoặc `StartSession` mới khi `PlaybackStopped` của phiên trước chưa về), `ConversationState` chuyển sang `Listening` (trạng thái mong muốn), nhưng `AdapterState.playback_stop_pending == true` chặn việc phát `Effect::StartCapture` cho tới khi `Event::PlaybackStopped` xác nhận loa đã dừng hoàn toàn.

---

## 3. Bảng chuyển trạng thái (State / Event / Next State / Effects)

Các quy tắc sau áp dụng cho cả sơ đồ và bảng bên dưới.

- Mỗi lệnh `StartCapture` cấp một `capture_id` mới. Bảng viết gọn bằng ký hiệu phiên S. Các callback thu âm và VAD phải gửi lại cả S và ID của lần thu ban đầu. Chỉ nhận tín hiệu VAD sau `CaptureStarted`. Adapter phải thực hiện các lệnh theo thứ tự và hoàn tất việc dừng thu trước khi dùng lại thiết bị.
- Thời điểm kết thúc lời nói phải từ lúc bắt đầu trở đi. Lần nói tiếp phải bắt đầu sau lần kết thúc trước. `SilenceElapsed` phải mang đúng `speech_ended_at_ms` của khoảng lặng đang chờ.
- Khi người dùng đã chọn `Mute` trong lúc xử lý hoặc phát lời đáp, mọi chuyển tiếp về `Listening` do `Interrupt` hoặc `Recover` sẽ về `Muted` và bỏ qua `StartCapture`. Các lệnh hủy vẫn chạy. Chỉ `Unmute` mới bỏ tắt tiếng trong phiên đó.

| Current State | Event | Guard / Điều kiện | Next State | Effects |
| --- | --- | --- | --- | --- |
| `Idle` / `Error(_)` | `StartSession(opts)` | `explicit_user_consent == true` và (`SingleTurn` hoặc `explicit_continuous_opt_in == true`); `!playback_stop_pending` | `Listening` (cấp `S_new`) | `[StartCapture(S_new)]` |
| `Idle` / `Error(_)` | `StartSession(opts)` | Hợp lệ nhưng `playback_stop_pending == true` | `Listening` (cấp `S_new`) | `[]` (chờ `PlaybackStopped`) |
| `Idle` / `Error(_)` | `StartSession(opts)` | Thiếu consent hoặc thiếu `explicit_continuous_opt_in` | Giữ nguyên | `[]` |
| Mọi trạng thái đang active | `StartSession(_)` | Đã có phiên active (`Listening`/`Processing`/`Speaking`/`Muted`) | Giữ nguyên | `[]` |
| `Listening` | `CaptureStarted(S)` | `S == active_session` và `capture_requested` | `Listening` (`capture_active = true`) | `[]` |
| `Listening` | `SpeechStarted(S, t)` | `S == active_session`, `capture_requested`, `!playback_active`, `!playback_stop_pending` | `Listening` (`UtterancePhase::InSpeech`) | `[]` |
| `Listening` | `SpeechEnded(S, t)` | Đang ở `InSpeech` và cùng `S` | `Listening` (`UtterancePhase::AwaitingSilence`) | `[]` |
| `Listening` | `SilenceElapsed(S, ms)` | Đang ở `AwaitingSilence`, cùng `S`, `ms >= silence_commit_ms` | `Processing(Recognizing)` (cấp `T_new`) | `[StopCapture(S), RequestRecognition(S, T_new)]` |
| `Listening` | `SilenceElapsed(S, ms)` | `WaitingForSpeech` hoặc `ms < silence_commit_ms` | `Listening` | `[]` |
| `Listening` | `Mute` | `capture_requested || capture_active` | `Muted` | `[StopCapture(S), DiscardPendingAudio(S)]` |
| `Listening` | `Mute` | Chưa mở capture (đang chờ `PlaybackStopped`) | `Muted` | `[]` |
| `Muted` | `Unmute` | `S == active_session`, `!playback_stop_pending` | `Listening` | `[StartCapture(S)]` |
| `Muted` | `Unmute` | `S == active_session`, `playback_stop_pending` | `Listening` | `[]` (chờ `PlaybackStopped`) |
| `Processing(Recognizing)` | `RecognitionCompleted(S, T)` | Khớp `(S, T)` | `Processing(AwaitingResponse)` | `[RequestResponse(S, T)]` |
| `Processing(Recognizing)` | `RecognitionFailed(S, T)` | Khớp `(S, T)` | `Error(RecognitionFailed)` | `[DiscardPendingAudio(S)]` |
| `Processing(Recognizing)` | `Interrupt` | Có `(S, T)` | `Listening` | `[CancelRecognition(S, T), DiscardPendingAudio(S), StartCapture(S)]` |
| `Processing(AwaitingResponse)` | `ResponseReady(S, T)` | Khớp `(S, T)` | `Speaking` | `[StartPlayback(S, T)]` |
| `Processing(AwaitingResponse)` | `Interrupt` | Có `(S, T)` | `Listening` | `[CancelResponse(S, T), StartCapture(S)]` |
| `Processing(_)` / `Speaking` | `Mute` / `Unmute` | Có phiên active | Giữ nguyên (cập nhật `mute_after_turn`) | `[]` |
| `Speaking` | `PlaybackStarted(S, T)` | Khớp `(S, T)` | `Speaking` (`playback_active = true`) | `[]` |
| `Speaking` | `PlaybackFinished(S, T)` | Khớp `(S, T)`, `Continuous`, `!mute_after_turn` | `Listening` | `[StartCapture(S)]` |
| `Speaking` | `PlaybackFinished(S, T)` | Khớp `(S, T)`, `Continuous`, `mute_after_turn` | `Muted` | `[]` |
| `Speaking` | `PlaybackFinished(S, T)` | Khớp `(S, T)`, `SingleTurn` | `Idle` | `[]` |
| `Speaking` | `PlaybackFailed(S, T)` | Khớp `(S, T)` | `Error(PlaybackFailed)` | `[StopPlayback(S, T)]` (`playback_stop_pending = true`) |
| `Speaking` | `Interrupt` | Khớp `(S, T)` | `Listening` (`playback_stop_pending = true`) | `[StopPlayback(S, T)]` (chưa phát `StartCapture`) |
| Bất kỳ | `PlaybackStopped(S, T)` | Khớp `pending_stop_playback == Some((S, T))`, đang ở `Listening` với `S_cur` | `Listening` (`playback_stop_pending = false`) | `[StartCapture(S_cur)]` |
| Bất kỳ | `PlaybackStopped(S, T)` | Khớp `pending_stop_playback == Some((S, T))`, không ở `Listening` | Giữ nguyên (`playback_stop_pending = false`) | `[]` |
| `Error(RecognitionFailed)` | `Recover` | Có phiên active | `Listening` | `[StartCapture(S)]` (nếu an toàn) |
| `Error(PlaybackFailed)` | `Recover` | `Continuous` | `Listening` | `[StartCapture(S)]` (nếu `!playback_stop_pending`, ngược lại `[]`) |
| `Error(PlaybackFailed)` | `Recover` | `SingleTurn` | `Idle` | `[]` |
| `Error(MicrophonePermissionRevoked)` | `Recover` / `Unmute` | Luôn bị từ chối | `Error(MicrophonePermissionRevoked)` | `[]` |
| Bất kỳ (có phiên active) | `EndSession` / `CompanionHidden` | Dọn sạch tài nguyên của trạng thái hiện tại | `Idle` | Tùy trạng thái: `StopCapture`+`DiscardPendingAudio`, `CancelRecognition`+`DiscardPendingAudio`, `CancelResponse`, hoặc `StopPlayback` |
| Bất kỳ (có phiên active) | `MicrophonePermissionRevoked` | Dọn sạch tài nguyên của trạng thái hiện tại | `Error(MicrophonePermissionRevoked)` | Giống `EndSession` |
| `Idle` | `EndSession` / `CompanionHidden` / `CompanionShown` / `MicrophonePermissionRevoked` | Không có phiên active | `Idle` | `[]` (idempotent) |
| Bất kỳ | `CompanionShown` | Không bao giờ tự bật mic | Giữ nguyên | `[]` |
| Bất kỳ | Callback cũ / trùng / sai thứ tự / VAD khi đang `Speaking` hoặc `Muted` | Không khớp điều kiện | Giữ nguyên | `[]` |

---

## 4. Quy tắc Session ID và Turn ID

Thiết kế tương thích trực tiếp với mô hình định danh hiện có của Orbit (`CompanionState.session` + `CompanionState.serial` trong `companion_win.rs`, `VoiceState.attempt` trong `voice.rs`, và `SpeechState.job_id` trong `speech.rs`):

1. **Newtype tách biệt kiểu (`SessionId(u64)`, `TurnId(u64)`):** Không thể truyền nhầm `SessionId` vào vị trí `TurnId` ở compile time; giá trị hợp lệ luôn `>= 1` (`0` bị từ chối bởi `::new(0)`).
2. **Tăng đơn điệu toàn vòng đời (`next_session_id`, `next_turn_id`):**
   - `SessionId` tăng lên mỗi lần `StartSession` hợp lệ.
   - `TurnId` tăng lên mỗi lần commit lượt nói mới và **không bao giờ reset về 1** khi sang phiên mới.
   - Sử dụng `checked_add(1)` để tránh overflow không an toàn.
3. **Liên kết chặt khi tích hợp với `CompanionState`:** Adapter 1.6.0 có thể ánh xạ `SessionId::get()` và `TurnId::get()` vào lớp hủy (`CancellationToken`) riêng cho Voice Companion hoặc gắn kèm cặp `(voice_session, voice_turn)` với `CompanionState.serial` mà không làm thay đổi cơ chế turn hiện có của Companion panel.
4. **Không kế thừa chế độ liên tục:** `active_mode` bị xóa về `None` ngay khi phiên kết thúc (`EndSession`, `CompanionHidden`, `MicrophonePermissionRevoked`, hoặc kết thúc `SingleTurn`). Phiên kế tiếp bắt buộc phải truyền `StartOptions` mới với `explicit_user_consent: true` và (nếu chọn `Continuous`) `explicit_continuous_opt_in: true`.

---

## 5. Quy tắc xử lý callback cũ (Stale, Duplicate & Out-of-order)

Mọi callback bất đồng bộ từ adapter (`CaptureStarted`, `CaptureStopped`, `SpeechStarted`, `SpeechEnded`, `SilenceElapsed`, `RecognitionCompleted`, `RecognitionFailed`, `ResponseReady`, `PlaybackStarted`, `PlaybackFinished`, `PlaybackStopped`, `PlaybackFailed`) đều phải qua 3 tầng kiểm tra:

1. **Khớp định danh phiên/lượt:**
   - Sự kiện cấp phiên phải khớp `active_session == Some(session)`.
   - Sự kiện cấp lượt phải khớp đồng thời `active_session == Some(session)` và `active_turn == Some(turn)`.
   - Riêng `PlaybackStopped` kiểm tra khớp `pending_stop_playback == Some((session, turn))` để dọn trạng thái phần cứng ngay cả khi phiên đã kết thúc hoặc chuyển sang phiên mới, nhưng **không bao giờ** kích hoạt hiệu ứng cho phiên cũ.
2. **Khớp trạng thái hiện tại:**
   - Ví dụ `RecognitionCompleted` chỉ hợp lệ ở `Processing(Recognizing)`; `ResponseReady` chỉ hợp lệ ở `Processing(AwaitingResponse)`; `PlaybackStarted`/`PlaybackFinished`/`PlaybackFailed` chỉ hợp lệ ở `Speaking`.
   - Callback trùng lặp (ví dụ `RecognitionCompleted` gửi 2 lần) tự động bị từ chối ở lần thứ 2 vì state đã chuyển sang `AwaitingResponse`.
3. **Vô hiệu hóa ngay tại thời điểm hủy:**
   - `Interrupt`, `EndSession`, `CompanionHidden`, `MicrophonePermissionRevoked`, `RecognitionFailed`, `PlaybackFailed` đều xóa `active_turn` (và `active_session` nếu kết thúc phiên) ngay lập tức trước khi chờ adapter phản hồi. Do đó mọi callback đến muộn đều vô hiệu với `[]`.

---

## 6. Các invariant về Privacy và Cancellation

1. **Khởi động im lặng:** `VoiceConversation::new` / `default` luôn ở `Idle`, không có session, không yêu cầu microphone.
2. **Consent tường minh cho mỗi phiên:** Không thể bật mic nếu `explicit_user_consent == false`; không thể bật nghe liên tục nếu `explicit_continuous_opt_in == false`.
3. **Không mang dữ liệu riêng tư trong state machine:** State machine không lưu PCM/WAV, transcript, prompt, câu trả lời AI, API key hay thông tin cửa sổ. Mọi `Effect` chỉ chứa metadata (`SessionId`, `TurnId`, `capture_id`).
4. **Không tự tạo yêu cầu cloud và không tự fallback provider:** State machine không có dependency mạng hay provider. Khi `RecognitionFailed` hoặc `PlaybackFailed`, hệ thống chuyển sang `Error(...)` có thể phục hồi thủ công, tuyệt đối không retry ngầm hay chuyển sang cloud provider khác.
5. **Tách biệt tín hiệu VAD và lệnh ngắt chủ động:** Các sự kiện `SpeechStarted` / `SpeechEnded` / `SilenceElapsed` bị bỏ qua hoàn toàn trong khi `Speaking`, `Processing`, `Muted`, `Idle`, `Error`, hoặc khi `playback_stop_pending == true`. Cần kiểm tra tiếng vọng trên thiết bị thật sau khi tích hợp.
6. **Không mở mic trước khi loa dừng hẳn:** Sau `Interrupt` ở `Speaking` (hoặc `EndSession` ở `Speaking` rồi `StartSession` mới ngay lập tức), `Effect::StartCapture` bị hoãn cho tới khi `Event::PlaybackStopped` khớp `(session, turn)` xác nhận playback cũ đã dừng an toàn.
7. **Ẩn Companion / thu hồi quyền mic cắt quyền nghe ngay lập tức:** `CompanionHidden` dừng capture/playback, hủy công việc tồn đọng, trả về `Idle`; `CompanionShown` luôn là no-op (`[]`). `MicrophonePermissionRevoked` dừng mọi hoạt động, khóa `Recover`/`Unmute`, buộc phải `StartSession` mới tường minh.
8. **Idempotency:** Các thao tác dừng lặp lại (`EndSession`, `CompanionHidden`, `Mute`, `Interrupt`, `MicrophonePermissionRevoked`) không phát sinh hiệu ứng dư thừa.

---

## 7. Danh sách test và kết quả

Tất cả 32 unit tests nằm trong `src/crates/orbit-core/src/companion/voice_session.rs` (`mod tests`), chạy thuần Rust không cần microphone, UI, network hay sleep thực:

| # | Tên test | Mục tiêu kiểm chứng | Kết quả |
| --- | --- | --- | --- |
| 1 | `startup_is_idle_and_never_auto_listens` | Khởi động ứng dụng ở `Idle`, không tự nghe | PASS |
| 2 | `start_session_requires_explicit_consent_and_continuous_opt_in` | `StartSession` từ chối khi thiếu consent hoặc thiếu opt-in liên tục | PASS |
| 3 | `two_utterances_separated_by_silence_create_exactly_two_turns` | Hai câu nói cách nhau bởi khoảng im lặng tạo đúng 2 lượt; im lặng trùng không tạo lượt 3 | PASS |
| 4 | `interrupt_during_processing_cancels_work_and_resumes_listening` | `Interrupt` trong `Recognizing` và `AwaitingResponse` | PASS |
| 5 | `interrupt_during_speaking_waits_for_playback_stopped_before_capture` | `Interrupt` trong `Speaking` dừng playback, chặn resume cũ, chờ `PlaybackStopped` mới `StartCapture` | PASS |
| 6 | `mute_during_listening_stops_capture_and_discards_audio` | `Mute` dừng thu âm, bỏ audio chờ, chặn VAD đến khi `Unmute` | PASS |
| 7 | `end_session_during_processing_stops_all_session_work` | `EndSession` trong `Recognizing` và `AwaitingResponse` | PASS |
| 8 | `end_session_during_speaking_stops_playback_and_never_restarts_capture` | `EndSession` trong `Speaking` dừng playback; `PlaybackStopped` về muộn không mở lại mic | PASS |
| 9 | `microphone_permission_revoked_during_listening_stops_capture` | Thu hồi quyền mic dừng capture, vào `Error`, chặn `Recover`/`Unmute` | PASS |
| 10 | `companion_hidden_ends_listening_and_reopening_stays_idle` | Ẩn Companion dừng thu âm; `CompanionShown` giữ nguyên `Idle` | PASS |
| 11 | `stale_transcript_after_cancellation_is_rejected` | `RecognitionCompleted` đến sau hủy bị bỏ qua | PASS |
| 12 | `stale_response_after_interrupt_is_rejected` | `ResponseReady` đến sau `Interrupt` bị bỏ qua, không phát âm | PASS |
| 13 | `stale_playback_finished_in_new_session_is_rejected` | `PlaybackFinished` của phiên cũ đến trong phiên mới bị bỏ qua | PASS |
| 14 | `duplicate_callbacks_are_ignored` | Callback trùng (`RecognitionCompleted`, `ResponseReady`, `PlaybackStarted`, `PlaybackFinished`) | PASS |
| 15 | `out_of_order_events_are_ignored` | Sự kiện sai thứ tự ở `Idle`, `Listening` (im lặng không có giọng nói), `Processing` | PASS |
| 16 | `recognition_failure_has_no_auto_fallback_and_recovers_explicitly` | Lỗi nhận diện vào `Error`, không fallback/retry ngầm, phục hồi tường minh | PASS |
| 17 | `playback_failure_has_no_auto_fallback_and_recovers_explicitly` | Lỗi phát âm vào `Error`, không fallback/retry ngầm, chờ `PlaybackStopped` khi phục hồi | PASS |
| 18 | `companion_playback_does_not_create_user_turn` | VAD trong lúc `Speaking` không tạo lượt người dùng mới | PASS |
| 19 | `continuous_mode_is_not_inherited_by_next_session` | Chế độ `Continuous` không kế thừa sang phiên sau; `SingleTurn` tự kết thúc sau 1 lượt | PASS |
| 20 | `repeated_stop_events_are_idempotent` | Các sự kiện dừng liên tiếp (`Interrupt`, `EndSession`, `CompanionHidden`, `Mute`) idempotent | PASS |
| 21 | `new_session_is_isolated_from_previous_session_work` | Toàn bộ 11 loại sự kiện trễ từ phiên cũ không ảnh hưởng phiên mới | PASS |
| 22 | `effects_contain_only_local_session_and_turn_identifiers` | Effect chỉ mang `SessionId`/`TurnId` cục bộ, không gọi cloud | PASS |
| 23 | `new_session_waits_for_previous_session_playback_stopped_before_capture` | Phiên mới mở ngay sau khi dừng phiên cũ vẫn chờ `PlaybackStopped` của phiên cũ | PASS |
| 24 | `short_silence_and_resumed_speech_stay_in_single_turn` | Im lặng chưa đủ ngưỡng và nói tiếp gộp vào đúng 1 lượt | PASS |
| 25 | `mute_during_speaking_transitions_to_muted_after_playback_finishes` | `Mute` trong lúc `Speaking` chuyển sang `Muted` sau khi nói xong thay vì mở mic | PASS |
| 26 | `companion_hidden_while_waiting_for_playback_stop_never_reopens_mic` | Ẩn Companion trong lúc chờ `PlaybackStopped` không mở lại mic khi playback dừng | PASS |
| 27 | `start_session_while_active_is_rejected_without_disruption` | `StartSession` khi đã có phiên active bị từ chối an toàn | PASS |
| 28 | `explicit_start_session_starts_fresh_session_after_permission_revoked` | `StartSession` mới sau khi cấp lại quyền mic hoạt động sạch | PASS |
| 29 | `session_and_turn_ids_never_repeat_across_sessions` | `SessionId` và `TurnId` tăng đơn điệu, không lặp lại qua nhiều phiên | PASS |
| 30 | `mute_survives_interrupt_and_recovery` | Giữ mic tắt khi ngắt hoặc phục hồi sau lỗi | PASS |
| 31 | `stale_capture_after_unmute_is_ignored` | Bỏ tín hiệu thu âm cũ sau khi mở lại mic trong cùng phiên | PASS |
| 32 | `out_of_order_speech_end_cannot_commit_a_turn` | Bỏ tín hiệu kết thúc có thời điểm trước lúc bắt đầu | PASS |

---

## 8. Interface dự kiến để kết nối 1.5.0 Offline Voice sau này

Khi tích hợp 1.6.0 trong `orbit-app`, lớp adapter điều phối trên Tao event loop sẽ đóng vai trò cầu nối mỏng giữa `VoiceConversation` và 3 thành phần thực thi:

```rust
// Minh họa contract dự kiến tại orbit-app (chưa triển khai trong VC-01):
//
// 1. Capture + VAD adapter (từ OV-04 / voice.rs + Silero VAD hoặc tương đương)
//    - Thực thi Effect::StartCapture { session, capture_id }
//    - Thực thi Effect::StopCapture { session }
//    - Thực thi Effect::DiscardPendingAudio { session }
//    - Phát các Event::CaptureStarted / CaptureStopped / SpeechStarted / SpeechEnded
//      / SilenceElapsed / MicrophonePermissionRevoked về Tao event loop.
//
// 2. Recognition + Companion pipeline adapter (từ OV-04 + companion_win.rs + pipeline.rs)
//    - Thực thi Effect::RequestRecognition { session, turn } với CancellationToken gắn (session, turn)
//    - Thực thi Effect::CancelRecognition { session, turn }
//    - Khi STT xong (local hoặc cloud đã được người dùng cấu hình), giữ transcript trong bộ nhớ
//      của adapter (gắn đúng (session, turn)) và báo Event::RecognitionCompleted { session, turn }
//      hoặc Event::RecognitionFailed { session, turn }.
//    - Thực thi Effect::RequestResponse { session, turn } bằng cách chuyển transcript qua pipeline
//      Companion hiện có (vẫn áp dụng đầy đủ Privacy Center, destination consent, app exclusions).
//    - Thực thi Effect::CancelResponse { session, turn }
//    - Khi reply sẵn sàng cho TTS -> phát Event::ResponseReady { session, turn }.
//
// 3. Playback adapter (từ OV-05 / speech.rs + tts.rs)
//    - Thực thi Effect::StartPlayback { session, turn } với CancellationToken gắn (session, turn)
//    - Thực thi Effect::StopPlayback { session, turn }
//    - Phát Event::PlaybackStarted / PlaybackFinished / PlaybackStopped / PlaybackFailed.
//      Lưu ý: chỉ phát PlaybackStopped khi audio output thực sự đã flush/stop hoàn toàn.
```

---

## 9. Những quyết định còn mở (cần chốt khi tích hợp audio thật)

1. **Thuật toán khử vọng (AEC — Acoustic Echo Cancellation):** Chưa quyết định sử dụng WebRTC AEC, OS-level AEC (Windows WASAPI / PipeWire / PulseAudio), hay chỉ dựa vào half-duplex gating (chờ `PlaybackStopped` trước khi `StartCapture`). State machine hiện tại thiết kế theo hướng **an toàn tối đa (half-duplex gating mặc định)** để không phụ thuộc AEC.
2. **Chiến lược barge-in bằng giọng nói (Voice Barge-in):** Hiện tại state machine yêu cầu `Event::Interrupt` tường minh (nút bấm hoặc phím tắt), không cho phép tín hiệu VAD thông thường cắt ngang `Speaking`. Nếu 1.6.0 muốn hỗ trợ voice barge-in sau khi có AEC đáng tin cậy, cần xác nhận ngưỡng confidence và cơ chế tránh false-trigger từ loa ngoài.
3. **Ngưỡng VAD và thời gian im lặng production (`silence_commit_ms`):** Giá trị `500 ms` trong `TurnDetectionConfig::default()` chỉ là hằng số mặc định phục vụ unit test. Ngưỡng production cho tiếng Việt, tiếng Anh và câu nói pha trộn (code-switching) cần đo đạc thực tế trên bộ fixture của OV-01.
4. **Hành vi `Interrupt` trong `SingleTurn` vs `Continuous`:** Hiện tại `Interrupt` chuyển về `Listening` để người dùng nói lại ngay trong phiên; cần xác nhận lại về mặt UX xem ở chế độ `SingleTurn`, nút `Interrupt` có nên quay về `Listening` hay tách thành `Stop` (`EndSession`) và `Speak again`.
5. **Thứ tự ưu tiên phím `Esc`:** Giữ nguyên `EscOwner` hiện có (`Voice` / `Speech` / `Companion`); cần chốt thứ tự ưu tiên chính xác khi Voice Companion chạy đồng thời với Companion panel đang mở.
6. **Lưu trữ lịch sử hội thoại thoại:** Chưa quyết định các lượt nói trong Companion voice session có đi qua `Continue in chat` / `chat-history.json` hay luôn là ephemeral theo mặc định của Companion panel (12 tin nhắn trong bộ nhớ).

---

## 10. Những hạng mục chưa thể kiểm chứng bằng mock

- Độ trễ audio end-to-end thực tế (mic open → VAD → STT → LLM → first TTS audio byte → speaker).
- Hiện tượng lọt âm từ loa vào microphone (acoustic echo / feedback loop) trên loa ngoài laptop Windows 10/11, Linux X11 và GNOME Wayland.
- Xung đột thiết bị âm thanh (Bluetooth HFP/HSP profile switching, mất kết nối micro giữa chừng, nhiều nguồn audio cùng lúc).
- Quyền microphone thực tế trên Windows Privacy Settings và Linux PipeWire/WebKitGTK hidden recorder reload.
- Hành vi focus (non-activating overlay), phím tắt toàn cục và `Esc` trên desktop thật.

---

## 11. Đề xuất giao diện (Wireframe / Mô tả — chưa chỉnh sửa UI thật)

Thiết kế đề xuất bám sát phong cách gọn nhẹ của Companion chat panel hiện tại (`PANEL_W = 300px`), không tự động mở mic khi mở panel, và luôn hiển thị rõ trạng thái microphone:

```text
┌──────────────────────────────────────────┐
│  Orbit Companion            [● Local] [×]│
├──────────────────────────────────────────┤
│  Trạng thái giọng nói (chỉ hiện khi bật) │
│  ┌────────────────────────────────────┐  │
│  │ (●) Listening…  ▂▄▆▃  [Continuous] │  │  <-- Trạng thái Listening (Mic indicator luôn rõ)
│  └────────────────────────────────────┘  │
│  [ Mute ]  [ Interrupt ]  [ End ]        │
├──────────────────────────────────────────┤
│  (Nội dung hội thoại Companion panel)    │
└──────────────────────────────────────────┘
```

### Mô tả các trạng thái hiển thị đề xuất

- **Idle (chưa bật phiên):** Hiển thị nút khởi tạo rõ ràng (`Start voice` cho `SingleTurn`, và tùy chọn tường minh `Continuous conversation` luôn tắt mặc định cho mỗi phiên). Không có chỉ báo mic hoạt động.
- **Listening:** Hiển thị chấm đỏ/sóng âm trực quan + nhãn `"Listening"` (hoặc `"Waiting for playback to stop…"` nếu `playback_stop_pending`), kèm nhãn chế độ (`Single turn` / `Continuous`). Nút khả dụng: **Mute**, **End**.
- **Thinking (`Processing`):** Hiển thị chỉ báo đang xử lý (`"Transcribing…"` ở `Recognizing`, `"Thinking…"` ở `AwaitingResponse`), tắt đèn mic. Nút khả dụng: **Interrupt**, **Mute** (tắt mic sau lượt), **End**.
- **Speaking:** Hiển thị chỉ báo loa đang phát (`"Speaking…"`), tắt đèn mic. Nút khả dụng: **Interrupt** (nổi bật để ngắt câu trả lời ngay), **Mute**, **End**.
- **Muted:** Hiển thị biểu tượng micro gạch chéo (`"Muted"`), không thu âm. Nút khả dụng: **Unmute**, **End**.
- **Error:** Hiển thị thông báo lỗi có thể phục hồi (không âm thầm đổi provider). Với lỗi recognition/playback: nút **Try again** (`Recover`) và **End**; với lỗi thu hồi quyền microphone: hướng dẫn cấp lại quyền và nút **Start voice** mới (không cho `Recover` trực tiếp).
