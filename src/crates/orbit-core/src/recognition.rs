//! Recognition policy only. No filesystem, credential lookup or provider fallback.
use serde::{Deserialize, Serialize};

pub const DEFAULT_MODEL_ID: &str = "whisper-small-q5-1";

pub fn valid_model_id(id: &str) -> bool {
    let upper = id.to_ascii_uppercase();
    !id.is_empty()
        && id.len() <= 120
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !(upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.as_bytes()[3].is_ascii_digit())
}

pub fn is_allowed_model_id(id: &str, catalog_ids: &[&str]) -> bool {
    valid_model_id(id) && (id == DEFAULT_MODEL_ID || catalog_ids.contains(&id))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RecognitionChoice {
    #[default]
    Gemini,
    Local,
    /// Untrusted or unreadable stored selection. Only explicit reselection clears it.
    Invalid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelReadiness {
    Missing,
    Installing,
    Ready,
    Damaged,
    Incompatible,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Route {
    Gemini,
    Local(String),
}

pub fn resolve(
    choice: RecognitionChoice,
    id: &str,
    catalog_ids: &[&str],
    state: ModelReadiness,
) -> Result<Route, ModelReadiness> {
    match choice {
        RecognitionChoice::Gemini => Ok(Route::Gemini),
        RecognitionChoice::Local if is_allowed_model_id(id, catalog_ids) => match state {
            ModelReadiness::Ready => Ok(Route::Local(id.to_string())),
            other => Err(other),
        },
        _ => Err(ModelReadiness::Incompatible),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_is_never_a_cloud_request() {
        for status in [
            ModelReadiness::Missing,
            ModelReadiness::Installing,
            ModelReadiness::Damaged,
            ModelReadiness::Incompatible,
        ] {
            assert_eq!(
                resolve(RecognitionChoice::Local, DEFAULT_MODEL_ID, &[], status),
                Err(status)
            );
        }
        assert_eq!(
            resolve(
                RecognitionChoice::Local,
                DEFAULT_MODEL_ID,
                &[],
                ModelReadiness::Ready
            ),
            Ok(Route::Local(DEFAULT_MODEL_ID.to_string()))
        );
        assert!(resolve(
            RecognitionChoice::Invalid,
            DEFAULT_MODEL_ID,
            &[],
            ModelReadiness::Ready
        )
        .is_err());
        assert!(resolve(
            RecognitionChoice::Local,
            "../bad",
            &[],
            ModelReadiness::Ready
        )
        .is_err());
    }

    #[test]
    fn supports_multiple_approved_model_ids_and_rejects_unapproved() {
        let catalog = [DEFAULT_MODEL_ID, "whisper-base-int8"];
        assert_eq!(
            resolve(
                RecognitionChoice::Local,
                "whisper-base-int8",
                &catalog,
                ModelReadiness::Ready
            ),
            Ok(Route::Local("whisper-base-int8".to_string()))
        );
        assert_eq!(
            resolve(
                RecognitionChoice::Local,
                "whisper-base-int8",
                &catalog,
                ModelReadiness::Missing
            ),
            Err(ModelReadiness::Missing)
        );
        for rejected in ["future", "../bad", "con", "com1", ""] {
            assert_eq!(
                resolve(
                    RecognitionChoice::Local,
                    rejected,
                    &catalog,
                    ModelReadiness::Ready
                ),
                Err(ModelReadiness::Incompatible)
            );
        }
        assert_eq!(
            resolve(
                RecognitionChoice::Local,
                "../bad",
                &["../bad"],
                ModelReadiness::Ready
            ),
            Err(ModelReadiness::Incompatible)
        );
    }

    #[test]
    fn cloud_default_does_not_require_local_resources() {
        assert_eq!(
            resolve(
                RecognitionChoice::default(),
                DEFAULT_MODEL_ID,
                &[],
                ModelReadiness::Missing
            ),
            Ok(Route::Gemini)
        );
    }
}
