//! A single-use recognizer bound before the microphone opens.
use orbit_core::recognition::{
    is_allowed_model_id, resolve, ModelReadiness, RecognitionChoice, Route,
};
use orbit_core::settings::{default_model, ProviderId, Settings};
use orbit_providers::{
    shared_client as recognition_client, CancellationToken, ErrorKind, ProviderError,
};
use std::{future::Future, pin::Pin};

pub const UNAVAILABLE: &str =
    "Local speech recognition is unavailable. Select Gemini in Settings to use the microphone.";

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

fn local_state(id: &str, catalog_ids: &[&str]) -> ModelReadiness {
    // A known preference is not evidence of an installed engine.
    if is_allowed_model_id(id, catalog_ids) {
        ModelReadiness::Missing
    } else {
        ModelReadiness::Incompatible
    }
}

pub fn readiness(cfg: &Settings) -> ModelReadiness {
    let ids = crate::model_catalog::approved_ids(crate::model_catalog::CATALOG);
    local_state(&cfg.stt_model_id, &ids)
}

pub fn prepare(
    choice: RecognitionChoice,
    id: &str,
    key: impl FnOnce() -> Option<String>,
) -> Result<Box<dyn Recognizer>, Blocked> {
    let ids = crate::model_catalog::approved_ids(crate::model_catalog::CATALOG);
    match resolve(choice, id, &ids, local_state(id, &ids)) {
        Ok(Route::Gemini) => Ok(Box::new(Gemini(key().ok_or(Blocked::NoKey)?))),
        Ok(Route::Local(_)) | Err(_) => Err(Blocked::Unavailable),
    }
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
        for choice in [RecognitionChoice::Local, RecognitionChoice::Invalid] {
            assert!(matches!(
                prepare(choice, DEFAULT_MODEL_ID, || panic!("key lookup")),
                Err(Blocked::Unavailable)
            ));
        }
        assert!(matches!(
            prepare(RecognitionChoice::Gemini, DEFAULT_MODEL_ID, || None),
            Err(Blocked::NoKey)
        ));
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
}
