//! OpenAI and Custom OpenAI-compatible control adapter.
use crate::control::{
    guarded_step, parse_step_text, prompt_text, Capabilities, ControlModel, StepRequest,
    UNUSABLE_ANSWER,
};
use crate::run::View;
use crate::vision::RULES;
use async_trait::async_trait;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use orbit_core::agent::Answer;
use orbit_core::control_model::NO_VISION;
use orbit_core::settings::ProviderId;
use orbit_providers::{
    http_error, net_error, openai::URL, shared_client, CancellationToken, ErrorKind, ProviderError,
};
use serde_json::{json, Value};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(30);
const COMPAT_TIMEOUT: Duration = Duration::from_secs(120);

pub struct OpenAi {
    key: Option<String>,
    model: String,
    url: String,
    compat: bool,
    client: reqwest::Client,
}

impl OpenAi {
    pub fn new(key: String, model: &str) -> Self {
        Self::with_url(key, model, URL)
    }

    pub fn with_url(key: String, model: &str, url: &str) -> Self {
        Self {
            key: Some(key),
            model: model.into(),
            url: url.into(),
            compat: false,
            client: shared_client().clone(),
        }
    }

    /// Custom OpenAI-compatible endpoint: text/controls only (`vision: false`), optional key, `max_tokens`.
    pub fn compatible(base: &str, key: Option<String>, model: &str) -> Self {
        let url = format!("{}/chat/completions", base.trim_end_matches('/'));
        Self {
            key,
            model: model.into(),
            url,
            compat: true,
            client: shared_client().clone(),
        }
    }
}

pub fn request_body(
    model: &str,
    compat: bool,
    task: &str,
    history: &[String],
    view: View<'_>,
) -> Value {
    let mut content = vec![json!({ "type": "text", "text": prompt_text(task, history, view) })];
    if let View::Picture(png) = view {
        content.push(json!({
            "type": "image_url",
            "image_url": { "url": format!("data:image/png;base64,{}", B64.encode(png)) }
        }));
    }
    let mut body = json!({
        "model": model,
        "messages": [
            { "role": "system", "content": RULES },
            { "role": "user", "content": content }
        ],
    });
    if compat {
        body["max_tokens"] = json!(1024);
    } else {
        body["max_completion_tokens"] = json!(1024);
        body["response_format"] = json!({ "type": "json_object" });
        if model.starts_with("gpt-6") {
            body["reasoning_effort"] = json!("none");
        }
    }
    body
}

#[async_trait]
impl ControlModel for OpenAi {
    fn provider(&self) -> ProviderId {
        if self.compat {
            ProviderId::Custom
        } else {
            ProviderId::Openai
        }
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            vision: !self.compat,
        }
    }

    async fn request(
        &self,
        req: &StepRequest<'_>,
        cancel: &CancellationToken,
    ) -> Result<Answer, ProviderError> {
        if self.compat && matches!(req.view, View::Picture(_)) {
            return Err(ProviderError::new(ErrorKind::Provider, NO_VISION));
        }
        let timeout = if self.compat { COMPAT_TIMEOUT } else { TIMEOUT };
        let work = async {
            let mut call = self.client.post(&self.url).json(&request_body(
                &self.model,
                self.compat,
                req.task,
                req.history,
                req.view,
            ));
            if let Some(k) = self.key.as_deref().filter(|k| !k.is_empty()) {
                call = call.bearer_auth(k);
            }
            let res = call.send().await.map_err(|_| net_error())?;
            if !res.status().is_success() {
                return Err(http_error(res.status().as_u16()));
            }
            let body: Value = res
                .json()
                .await
                .map_err(|_| ProviderError::new(ErrorKind::Provider, UNUSABLE_ANSWER))?;
            let text = body["choices"][0]["message"]["content"]
                .as_str()
                .unwrap_or("");
            parse_step_text(text)
        };
        guarded_step(cancel, timeout, work).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_shape_differs_between_openai_and_custom() {
        let oa = request_body("gpt-6-luna", false, "t", &[], View::Picture(&[1, 2, 3]));
        assert_eq!(oa["max_completion_tokens"], 1024);
        assert_eq!(oa["response_format"]["type"], "json_object");
        assert_eq!(oa["reasoning_effort"], "none");
        assert_eq!(
            oa["messages"][1]["content"][1]["image_url"]["url"],
            "data:image/png;base64,AQID"
        );
        assert_eq!(oa["messages"][0]["content"], RULES);

        let other = request_body("gpt-4o", false, "t", &[], View::Text);
        assert!(other.get("reasoning_effort").is_none());
        assert_eq!(other["messages"][1]["content"].as_array().unwrap().len(), 1);

        let cu = request_body("local-m", true, "t", &[], View::Controls("- btn"));
        assert_eq!(cu["max_tokens"], 1024);
        assert!(cu.get("max_completion_tokens").is_none());
        assert!(cu.get("response_format").is_none());
        assert!(cu.get("reasoning_effort").is_none());
    }
}
