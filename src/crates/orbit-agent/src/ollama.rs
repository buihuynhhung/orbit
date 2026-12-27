//! Ollama local control adapter.
use crate::control::{
    guarded_step, parse_step_text, prompt_text, Capabilities, ControlModel, StepRequest,
    UNUSABLE_ANSWER,
};
use crate::run::View;
use crate::vision::RULES;
use async_trait::async_trait;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use orbit_core::agent::Answer;
use orbit_core::control_model::{NO_VISION, OLLAMA_MISSING};
use orbit_core::settings::ProviderId;
use orbit_providers::{
    net_error, ollama::DEFAULT_URL, shared_client, CancellationToken, ErrorKind, ProviderError,
};
use serde_json::{json, Value};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(120);

pub struct Ollama {
    model: String,
    base: String,
    vision: bool,
    client: reqwest::Client,
}

impl Ollama {
    pub fn new(model: &str, vision: bool) -> Self {
        Self::with_base(model, DEFAULT_URL, vision)
    }

    pub fn with_base(model: &str, base: &str, vision: bool) -> Self {
        Self {
            model: model.into(),
            base: base.trim_end_matches('/').into(),
            vision,
            client: shared_client().clone(),
        }
    }
}

pub fn request_body(model: &str, task: &str, history: &[String], view: View<'_>) -> Value {
    let mut user = json!({
        "role": "user",
        "content": prompt_text(task, history, view),
    });
    if let View::Picture(png) = view {
        user["images"] = json!([B64.encode(png)]);
    }
    json!({
        "model": model,
        "stream": false,
        "think": false,
        "format": "json",
        "options": { "temperature": 0, "num_predict": 1024 },
        "messages": [
            { "role": "system", "content": RULES },
            user
        ],
    })
}

#[async_trait]
impl ControlModel for Ollama {
    fn provider(&self) -> ProviderId {
        ProviderId::Ollama
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            vision: self.vision,
        }
    }

    async fn request(
        &self,
        req: &StepRequest<'_>,
        cancel: &CancellationToken,
    ) -> Result<Answer, ProviderError> {
        if !self.vision && matches!(req.view, View::Picture(_)) {
            return Err(ProviderError::new(ErrorKind::Provider, NO_VISION));
        }
        let work = async {
            let res = self
                .client
                .post(format!("{}/api/chat", self.base))
                .json(&request_body(&self.model, req.task, req.history, req.view))
                .send()
                .await
                .map_err(|_| net_error())?;
            let status = res.status();
            if !status.is_success() {
                if status.as_u16() == 404 {
                    return Err(ProviderError::new(ErrorKind::NoModel, OLLAMA_MISSING));
                }
                return Err(orbit_providers::http_error(status.as_u16()));
            }
            let body: Value = res
                .json()
                .await
                .map_err(|_| ProviderError::new(ErrorKind::Provider, UNUSABLE_ANSWER))?;
            let text = body["message"]["content"].as_str().unwrap_or("");
            parse_step_text(text)
        };
        guarded_step(cancel, TIMEOUT, work).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_sets_json_format_and_optional_images() {
        let pic = request_body("qwen3-vl:4b", "t", &[], View::Picture(&[1, 2, 3]));
        assert_eq!(pic["stream"], false);
        assert_eq!(pic["think"], false);
        assert_eq!(pic["format"], "json");
        assert_eq!(pic["options"]["temperature"], 0);
        assert_eq!(pic["options"]["num_predict"], 1024);
        assert_eq!(pic["messages"][1]["images"], json!(["AQID"]));
        assert_eq!(pic["messages"][0]["content"], RULES);

        let txt = request_body("qwen3:4b", "t", &[], View::Text);
        assert!(txt["messages"][1].get("images").is_none());
    }
}
