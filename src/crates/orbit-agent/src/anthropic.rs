//! Anthropic control adapter.
use crate::control::{
    guarded_step, parse_step_text, prompt_text, Capabilities, ControlModel, StepRequest,
    UNUSABLE_ANSWER,
};
use crate::run::View;
use crate::vision::RULES;
use async_trait::async_trait;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use orbit_core::agent::Answer;
use orbit_core::settings::ProviderId;
use orbit_providers::{
    anthropic::URL, http_error, net_error, shared_client, CancellationToken, ErrorKind,
    ProviderError,
};
use serde_json::{json, Value};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(30);

pub struct Anthropic {
    key: String,
    model: String,
    url: String,
    client: reqwest::Client,
}

impl Anthropic {
    pub fn new(key: String, model: &str) -> Self {
        Self::with_url(key, model, URL)
    }

    pub fn with_url(key: String, model: &str, url: &str) -> Self {
        Self {
            key,
            model: model.into(),
            url: url.into(),
            client: shared_client().clone(),
        }
    }
}

pub fn request_body(model: &str, task: &str, history: &[String], view: View<'_>) -> Value {
    let mut content = Vec::new();
    if let View::Picture(png) = view {
        content.push(json!({
            "type": "image",
            "source": {
                "type": "base64",
                "media_type": "image/png",
                "data": B64.encode(png),
            }
        }));
    }
    content.push(json!({ "type": "text", "text": prompt_text(task, history, view) }));
    json!({
        "model": model,
        "max_tokens": 1024,
        "temperature": 0,
        "system": RULES,
        "messages": [{ "role": "user", "content": content }],
    })
}

#[async_trait]
impl ControlModel for Anthropic {
    fn provider(&self) -> ProviderId {
        ProviderId::Anthropic
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities { vision: true }
    }

    async fn request(
        &self,
        req: &StepRequest<'_>,
        cancel: &CancellationToken,
    ) -> Result<Answer, ProviderError> {
        let work = async {
            let res = self
                .client
                .post(&self.url)
                .header("x-api-key", &self.key)
                .header("anthropic-version", "2023-06-01")
                .json(&request_body(&self.model, req.task, req.history, req.view))
                .send()
                .await
                .map_err(|_| net_error())?;
            if !res.status().is_success() {
                return Err(http_error(res.status().as_u16()));
            }
            let body: Value = res
                .json()
                .await
                .map_err(|_| ProviderError::new(ErrorKind::Provider, UNUSABLE_ANSWER))?;
            let text: String = body["content"]
                .as_array()
                .map(|blocks| {
                    blocks
                        .iter()
                        .filter(|b| b["type"] == "text")
                        .map(|b| b["text"].as_str().unwrap_or(""))
                        .collect()
                })
                .unwrap_or_default();
            parse_step_text(&text)
        };
        guarded_step(cancel, TIMEOUT, work).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_places_image_only_for_picture() {
        let pic = request_body("claude-haiku-5-5", "t", &[], View::Picture(&[1, 2, 3]));
        assert_eq!(pic["system"], RULES);
        assert_eq!(pic["temperature"], 0);
        assert_eq!(pic["max_tokens"], 1024);
        assert_eq!(pic["messages"][0]["content"][0]["source"]["data"], "AQID");
        assert_eq!(pic["messages"][0]["content"][1]["type"], "text");

        let txt = request_body("claude-haiku-5-5", "t", &[], View::Text);
        assert_eq!(txt["messages"][0]["content"].as_array().unwrap().len(), 1);
        assert_eq!(txt["messages"][0]["content"][0]["type"], "text");
    }
}
