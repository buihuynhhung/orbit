//! Common adapter contract for Computer control models (1.8.0).
//! One trait across Gemini, OpenAI, Anthropic, Ollama and Custom compatible endpoints.
use crate::anthropic::Anthropic;
use crate::ollama::Ollama;
use crate::openai::OpenAi;
use crate::run::View;
use crate::vision::Gemini;
use async_trait::async_trait;
use orbit_core::agent::{parse_answer, Answer};
use orbit_core::control_model::{ControlRoute, NO_VISION, ROUTE_CHANGED};
use orbit_core::settings::ProviderId;
use orbit_providers::{CancellationToken, ErrorKind, ProviderError};
use std::future::Future;
use std::time::Duration;

pub const UNUSABLE_ANSWER: &str = "The model's answer could not be used.";
const RETRY_WAIT: Duration = if cfg!(test) {
    Duration::from_millis(10)
} else {
    Duration::from_millis(800)
};

pub struct StepRequest<'a> {
    pub task: &'a str,
    pub history: &'a [String],
    /// What the loop could see: nothing, the front app's controls, or the screen.
    pub view: View<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capabilities {
    pub vision: bool,
}

#[async_trait]
pub trait ControlModel: Send + Sync {
    fn provider(&self) -> ProviderId;
    fn capabilities(&self) -> Capabilities;
    /// One HTTP attempt with no retry.
    async fn request(
        &self,
        req: &StepRequest<'_>,
        cancel: &CancellationToken,
    ) -> Result<Answer, ProviderError>;
}

/// Shared prompt text sent by every control adapter.
pub fn prompt_text(task: &str, history: &[String], view: View<'_>) -> String {
    let done = if history.is_empty() {
        "(nothing yet)".to_string()
    } else {
        history
            .iter()
            .enumerate()
            .map(|(i, h)| format!("{}. {h}", i + 1))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let task: String = task.chars().take(1000).collect();
    let seen = match view {
        View::Picture(_) => "The current screen is attached. Give the next steps.".to_string(),
        View::Controls(list) => format!(
            "No screenshot is attached. The app in front has these controls (kind, \"name\", grid point of the middle):\n{list}\nGive the next steps, or ask to look to get the screenshot."
        ),
        View::Text => "No screenshot is attached. Give the next steps, or ask to look.".to_string(),
    };
    format!("Task: {task}\nSteps already done:\n{done}\n{seen}")
}

/// Parses untrusted model text into a validated `Answer`.
pub(crate) fn parse_step_text(text: &str) -> Result<Answer, ProviderError> {
    parse_answer(text).ok_or_else(|| ProviderError::new(ErrorKind::Provider, UNUSABLE_ANSWER))
}

/// Races one adapter attempt against cancellation and a timeout.
pub(crate) async fn guarded_step(
    cancel: &CancellationToken,
    timeout: Duration,
    work: impl Future<Output = Result<Answer, ProviderError>>,
) -> Result<Answer, ProviderError> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(ProviderError::new(ErrorKind::Cancelled, "Cancelled.")),
        _ = tokio::time::sleep(timeout) => Err(ProviderError::new(ErrorKind::Timeout, "The request timed out.")),
        r = work => r,
    }
}

/// One request per step, rejecting screenshots on non-vision models before sending anything.
/// Retries once on transient Provider or Network errors on the same adapter.
pub async fn next_step(
    model: &dyn ControlModel,
    req: &StepRequest<'_>,
    cancel: &CancellationToken,
) -> Result<Answer, ProviderError> {
    if matches!(req.view, View::Picture(_)) && !model.capabilities().vision {
        return Err(ProviderError::new(ErrorKind::Provider, NO_VISION));
    }
    match model.request(req, cancel).await {
        Err(e)
            if matches!(e.kind, ErrorKind::Provider | ErrorKind::Network)
                && !cancel.is_cancelled() =>
        {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => Err(ProviderError::new(ErrorKind::Cancelled, "Cancelled.")),
                _ = tokio::time::sleep(RETRY_WAIT) => model.request(req, cancel).await,
            }
        }
        r => r,
    }
}

/// Binds one control route and adapter to a single run. Any change stops the run without sending
/// anything to the new endpoint.
pub struct BoundControl {
    route: ControlRoute,
    model: Box<dyn ControlModel>,
}

impl BoundControl {
    pub fn new(route: ControlRoute, model: Box<dyn ControlModel>) -> Self {
        Self { route, model }
    }

    pub fn route(&self) -> &ControlRoute {
        &self.route
    }

    pub fn capabilities(&self) -> Capabilities {
        self.model.capabilities()
    }

    pub async fn next(
        &self,
        current: Result<ControlRoute, String>,
        req: &StepRequest<'_>,
        cancel: &CancellationToken,
    ) -> Result<Answer, ProviderError> {
        if current.as_ref() != Ok(&self.route) {
            return Err(ProviderError::new(ErrorKind::Provider, ROUTE_CHANGED));
        }
        next_step(self.model.as_ref(), req, cancel).await
    }
}

/// Builds the production adapter for a resolved control route.
pub fn build(route: &ControlRoute, key: Option<String>, vision: bool) -> Box<dyn ControlModel> {
    match route.provider {
        ProviderId::Gemini => Box::new(Gemini::new(key.unwrap_or_default(), &route.model)),
        ProviderId::Openai => Box::new(OpenAi::new(key.unwrap_or_default(), &route.model)),
        ProviderId::Anthropic => Box::new(Anthropic::new(key.unwrap_or_default(), &route.model)),
        ProviderId::Ollama => Box::new(Ollama::new(&route.model, vision)),
        ProviderId::Custom => Box::new(OpenAi::compatible(&route.endpoint, key, &route.model)),
    }
}
