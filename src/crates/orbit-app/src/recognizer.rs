//! A single-use recognizer bound before the microphone opens.
use crate::model_catalog::{self, Model, States, CATALOG};
use crate::model_store;
use orbit_core::recognition::{
    is_allowed_model_id, resolve, ModelReadiness, RecognitionChoice, Route,
};
use orbit_core::settings::{default_model, ProviderId, Settings};
use orbit_core::voice::{has_speech_energy, wav_to_16k_mono};
use orbit_providers::{
    shared_client as recognition_client, CancellationToken, ErrorKind, ProviderError,
};
use std::path::{Path, PathBuf};
use std::{future::Future, pin::Pin};
use tokio::sync::Semaphore;

pub const UNAVAILABLE: &str =
    "Local speech recognition is unavailable. Download a speech model or select Gemini in Settings to use the microphone.";

const MAX_TRANSCRIPT_CHARS: usize = 4000;
const LOCAL_THREADS: i32 = 4;

/// Serialize local CPU inference so rapid cancel/restart cannot pile up
/// overlapping whisper.cpp workers.
static LOCAL_WORKER: Semaphore = Semaphore::const_new(1);

#[derive(Debug)]
pub enum Blocked {
    Unavailable,
    NoKey,
}

type Job = Pin<Box<dyn Future<Output = Result<String, ProviderError>> + Send>>;

pub trait Recognizer: Send {
    fn transcribe(self: Box<Self>, wav: Vec<u8>, cancel: CancellationToken) -> Job;
}

struct Gemini(String);

impl Recognizer for Gemini {
    fn transcribe(self: Box<Self>, wav: Vec<u8>, cancel: CancellationToken) -> Job {
        Box::pin(async move {
            orbit_providers::stt::transcribe_gemini(
                recognition_client(),
                default_model(ProviderId::Gemini),
                &wav,
                Some(&self.0),
                &cancel,
            )
            .await
        })
    }
}

struct LocalWhisper {
    root: PathBuf,
    model: Model,
}

fn clean_local_transcript(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "[blank_audio]"
            | "(blank audio)"
            | "[silence]"
            | "(silence)"
            | "[inaudible]"
            | "(inaudible)"
            | "[no speech]"
            | "(no speech)"
            | "[music]"
            | "(music)"
    ) {
        return String::new();
    }
    trimmed.chars().take(MAX_TRANSCRIPT_CHARS).collect()
}

fn run_local_whisper(
    root: &Path,
    model: &Model,
    wav: &[u8],
    cancel: &CancellationToken,
) -> Result<String, ProviderError> {
    if cancel.is_cancelled() {
        return Err(ProviderError::new(ErrorKind::Cancelled, "Cancelled"));
    }
    let Some(samples) = wav_to_16k_mono(wav) else {
        return Err(ProviderError::new(ErrorKind::Provider, "Could not record."));
    };
    if !has_speech_energy(&samples) {
        return Ok(String::new());
    }
    let lease = model_store::acquire_verified(root, model, cancel).map_err(|e| {
        if e.kind() == std::io::ErrorKind::Interrupted && cancel.is_cancelled() {
            ProviderError::new(ErrorKind::Cancelled, "Cancelled")
        } else {
            ProviderError::new(
                ErrorKind::NoModel,
                "Local speech model could not be verified. Repair or redownload it in Settings.",
            )
        }
    })?;
    let Some(model_path) = lease.paths.first() else {
        return Err(ProviderError::new(
            ErrorKind::NoModel,
            "Local speech model is missing.",
        ));
    };
    let mut ctx_params = whisper_rs::WhisperContextParameters::default();
    ctx_params.use_gpu(false);
    let ctx = whisper_rs::WhisperContext::new_with_params(
        model_path.to_string_lossy().as_ref(),
        ctx_params,
    )
    .map_err(|_| {
        ProviderError::new(ErrorKind::NoModel, "Could not load the local speech model.")
    })?;
    if cancel.is_cancelled() {
        return Err(ProviderError::new(ErrorKind::Cancelled, "Cancelled"));
    }
    let mut state = ctx.create_state().map_err(|_| {
        ProviderError::new(
            ErrorKind::Provider,
            "Could not start local speech recognition.",
        )
    })?;
    let threads = std::thread::available_parallelism()
        .map(|n| (n.get() as i32).clamp(1, LOCAL_THREADS))
        .unwrap_or(LOCAL_THREADS);
    let mut params =
        whisper_rs::FullParams::new(whisper_rs::SamplingStrategy::Greedy { best_of: 1 });
    params.set_n_threads(threads);
    params.set_language(None);
    params.set_translate(false);
    params.set_no_context(true);
    params.set_temperature(0.0);
    params.set_temperature_inc(0.0);
    params.set_suppress_blank(true);
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    let abort_cancel = cancel.clone();
    let abort: Box<dyn FnMut() -> bool> = Box::new(move || abort_cancel.is_cancelled());
    params.set_abort_callback_safe::<_, Box<dyn FnMut() -> bool>>(abort);
    let full = state.full(params, &samples);
    if cancel.is_cancelled() {
        return Err(ProviderError::new(ErrorKind::Cancelled, "Cancelled"));
    }
    full.map_err(|_| {
        ProviderError::new(ErrorKind::Provider, "Could not transcribe that locally.")
    })?;
    let mut out = String::new();
    for i in 0..state.full_n_segments() {
        if let Some(seg) = state.get_segment(i) {
            if let Ok(text) = seg.to_str_lossy() {
                if !out.is_empty() && !text.starts_with(char::is_whitespace) {
                    out.push(' ');
                }
                out.push_str(&text);
            }
        }
    }
    drop(state);
    drop(ctx);
    drop(lease);
    Ok(clean_local_transcript(&out))
}

impl Recognizer for LocalWhisper {
    fn transcribe(self: Box<Self>, wav: Vec<u8>, cancel: CancellationToken) -> Job {
        Box::pin(async move {
            let _permit = tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    return Err(ProviderError::new(ErrorKind::Cancelled, "Cancelled"));
                }
                permit = LOCAL_WORKER.acquire() => {
                    permit.map_err(|_| ProviderError::new(ErrorKind::Provider, "Local speech worker unavailable."))?
                }
            };
            if cancel.is_cancelled() {
                return Err(ProviderError::new(ErrorKind::Cancelled, "Cancelled"));
            }
            let root = self.root;
            let model = self.model;
            let worker_cancel = cancel.clone();
            tokio::task::spawn_blocking(move || {
                run_local_whisper(&root, &model, &wav, &worker_cancel)
            })
            .await
            .map_err(|_| ProviderError::new(ErrorKind::Provider, "Local speech worker failed."))?
        })
    }
}

fn local_state(id: &str, catalog_ids: &[&str]) -> ModelReadiness {
    if is_allowed_model_id(id, catalog_ids) {
        ModelReadiness::Missing
    } else {
        ModelReadiness::Incompatible
    }
}

pub fn readiness_from_states(cfg: &Settings, states: &States) -> ModelReadiness {
    if let Some((_, status)) = states.iter().find(|s| s.0 == cfg.stt_model_id) {
        return *status;
    }
    let ids = model_catalog::approved_ids(CATALOG);
    local_state(&cfg.stt_model_id, &ids)
}

fn prepare_for_catalog(
    root: &Path,
    catalog: &[Model],
    choice: RecognitionChoice,
    id: &str,
    key: impl FnOnce() -> Option<String>,
) -> Result<Box<dyn Recognizer>, Blocked> {
    let ids = model_catalog::approved_ids(catalog);
    let model = model_catalog::find(catalog, id);
    let state = match model {
        Some(m) if model_store::has_active_version(root, &m) => ModelReadiness::Ready,
        Some(_) => ModelReadiness::Missing,
        None => local_state(id, &ids),
    };
    match resolve(choice, id, &ids, state) {
        Ok(Route::Gemini) => Ok(Box::new(Gemini(key().ok_or(Blocked::NoKey)?))),
        Ok(Route::Local(_)) => match model {
            Some(m) => Ok(Box::new(LocalWhisper {
                root: root.to_path_buf(),
                model: m,
            })),
            None => Err(Blocked::Unavailable),
        },
        Err(_) => Err(Blocked::Unavailable),
    }
}

pub fn prepare(
    root: &Path,
    choice: RecognitionChoice,
    id: &str,
    key: impl FnOnce() -> Option<String>,
) -> Result<Box<dyn Recognizer>, Blocked> {
    prepare_for_catalog(root, CATALOG, choice, id, key)
}

pub async fn dispatch(
    engine: Box<dyn Recognizer>,
    wav: Vec<u8>,
    cancel: CancellationToken,
) -> Result<String, ProviderError> {
    if cancel.is_cancelled() {
        return Err(ProviderError::new(ErrorKind::Cancelled, "Cancelled"));
    }
    engine.transcribe(wav, cancel).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::recoverable::Temp;

    fn silent_wav(samples: usize) -> Vec<u8> {
        let bytes = samples * 2;
        let mut v = Vec::with_capacity(44 + bytes);
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&((36 + bytes) as u32).to_le_bytes());
        v.extend_from_slice(b"WAVEfmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&16_000u32.to_le_bytes());
        v.extend_from_slice(&32_000u32.to_le_bytes());
        v.extend_from_slice(&2u16.to_le_bytes());
        v.extend_from_slice(&16u16.to_le_bytes());
        v.extend_from_slice(b"data");
        v.extend_from_slice(&(bytes as u32).to_le_bytes());
        v.extend(std::iter::repeat_n(0u8, bytes));
        v
    }

    #[tokio::test]
    async fn ov02_recognition_never_replays_audio_to_a_redirect_target() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;
        let addresses: &[std::net::SocketAddr] = &[
            ([0, 0, 0, 0, 0, 0, 0, 1], 0).into(),
            ([127, 0, 0, 1], 0).into(),
        ];
        let origin = TcpListener::bind(addresses).await.unwrap();
        let other = TcpListener::bind(addresses).await.unwrap();
        let base = format!("http://{}", origin.local_addr().unwrap());
        let redirect = async {
            let (mut socket, _) = origin.accept().await.unwrap();
            let mut buf = [0; 4096];
            let mut used = 0;
            while !buf[..used].windows(8).any(|w| w == b"YWJjZGVm") {
                let n = socket.read(&mut buf[used..]).await.unwrap();
                assert_ne!(n, 0);
                used += n;
            }
            let target = other.local_addr().unwrap();
            let reply = format!("HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{target}/other\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            socket.write_all(reply.as_bytes()).await.unwrap();
            socket.shutdown().await.unwrap();
            let _ = socket.read(&mut [0]).await;
        };
        let client = recognition_client();
        let cancel = CancellationToken::new();
        let request = orbit_providers::stt::transcribe(
            client,
            &base,
            "test",
            b"abcdef",
            Some("synthetic"),
            &cancel,
        );
        tokio::select! {
            (result, ()) = async { tokio::join!(request, redirect) } => assert!(result.is_err()),
            _ = other.accept() => panic!("unapproved receiver contacted"),
            _ = tokio::time::sleep(std::time::Duration::from_secs(5)) => panic!("fixture timed out"),
        }
    }

    #[test]
    fn unavailable_never_looks_up_a_cloud_key() {
        use orbit_core::recognition::DEFAULT_MODEL_ID;
        let tmp = Temp::new();
        for choice in [RecognitionChoice::Local, RecognitionChoice::Invalid] {
            assert!(matches!(
                prepare(&tmp.0.dir, choice, DEFAULT_MODEL_ID, || panic!(
                    "key lookup"
                )),
                Err(Blocked::Unavailable)
            ));
        }
        assert!(matches!(
            prepare(
                &tmp.0.dir,
                RecognitionChoice::Gemini,
                DEFAULT_MODEL_ID,
                || None
            ),
            Err(Blocked::NoKey)
        ));
    }

    #[tokio::test]
    async fn ready_local_model_prepares_without_key_lookup_and_rejects_silence_offline() {
        use std::io::Write;
        const ASSET: model_catalog::Asset = model_catalog::Asset {
            name: "model.bin",
            url: "https://models.example.org/model.bin",
            bytes: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        };
        const MODEL: Model = Model {
            id: "synthetic",
            version: 1,
            files: &[ASSET],
            languages: "vi,en",
            license: "MIT",
        };
        let tmp = Temp::new();
        let token = CancellationToken::new();
        model_store::install(&tmp.0.dir, &MODEL, &token, |_, f| f.write_all(b"abc")).unwrap();
        let engine = prepare_for_catalog(
            &tmp.0.dir,
            &[MODEL],
            RecognitionChoice::Local,
            MODEL.id,
            || panic!("local mode must never look up a Gemini key"),
        )
        .unwrap();
        // Silent audio returns empty transcript without loading the model.
        let out = dispatch(engine, silent_wav(8000), CancellationToken::new())
            .await
            .unwrap();
        assert!(out.is_empty());

        // Malformed WAV is rejected cleanly without touching the model.
        let engine2 = prepare_for_catalog(
            &tmp.0.dir,
            &[MODEL],
            RecognitionChoice::Local,
            MODEL.id,
            || panic!("key lookup"),
        )
        .unwrap();
        let err = dispatch(engine2, b"not-a-wav".to_vec(), CancellationToken::new())
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Provider);
    }

    #[test]
    fn clean_local_transcript_filters_blank_markers_and_caps_length() {
        for blank in ["", "   ", "[BLANK_AUDIO]", "(silence)", "[Music]"] {
            assert_eq!(clean_local_transcript(blank), "");
        }
        assert_eq!(
            clean_local_transcript("  Xin chào Orbit  "),
            "Xin chào Orbit"
        );
        let long = "a".repeat(MAX_TRANSCRIPT_CHARS + 50);
        assert_eq!(clean_local_transcript(&long).len(), MAX_TRANSCRIPT_CHARS);
    }

    #[test]
    fn local_state_tracks_approved_catalog_ids() {
        let catalog = ["whisper-base-int8"];
        assert_eq!(
            local_state("whisper-base-int8", &catalog),
            ModelReadiness::Missing
        );
        assert_eq!(
            local_state("future", &catalog),
            ModelReadiness::Incompatible
        );
        assert_eq!(
            local_state("../bad", &catalog),
            ModelReadiness::Incompatible
        );
    }

    #[tokio::test]
    async fn cancelled_before_dispatch_never_invokes_an_engine() {
        struct Unexpected;
        impl Recognizer for Unexpected {
            fn transcribe(self: Box<Self>, _: Vec<u8>, _: CancellationToken) -> Job {
                panic!("unexpected dispatch")
            }
        }
        let token = CancellationToken::new();
        token.cancel();
        assert_eq!(
            dispatch(Box::new(Unexpected), vec![], token)
                .await
                .unwrap_err()
                .kind,
            ErrorKind::Cancelled
        );
    }

    #[tokio::test]
    async fn a_failed_engine_is_never_retried_elsewhere() {
        struct Offline;
        impl Recognizer for Offline {
            fn transcribe(self: Box<Self>, _: Vec<u8>, _: CancellationToken) -> Job {
                Box::pin(async { Err(ProviderError::new(ErrorKind::NoModel, "missing")) })
            }
        }
        let error = dispatch(Box::new(Offline), vec![], CancellationToken::new())
            .await
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::NoModel);
    }

    #[tokio::test]
    #[ignore = "requires the OV-01 model and synthetic WAV in results/tmp/ov01"]
    async fn ov04_local_whisper_transcribes_real_ov01_fixture() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../results/tmp/ov01");
        let model_src = fixtures.join("ggml-small-q5_1.bin");
        let wav_src = fixtures.join("en-0-3.wav");
        assert!(model_src.is_file(), "missing OV-01 model");
        assert!(wav_src.is_file(), "missing OV-01 WAV");
        let tmp = Temp::new();
        let model = CATALOG[0];
        let dir = tmp.0.dir.join("speech-models").join(model.id).join("a");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(model_src, dir.join(model.files[0].name)).unwrap();
        std::fs::write(
            tmp.0
                .dir
                .join("speech-models")
                .join(model.id)
                .join("active"),
            format!("{} a", model.version),
        )
        .unwrap();
        let wav = std::fs::read(wav_src).unwrap();
        let engine = prepare(&tmp.0.dir, RecognitionChoice::Local, model.id, || {
            panic!("local transcription must never request a Gemini key")
        })
        .unwrap();
        let transcript = dispatch(engine, wav, CancellationToken::new())
            .await
            .unwrap();
        assert!(!transcript.trim().is_empty());
    }
}
