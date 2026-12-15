use crate::{Journal, Phase, ValidatedPayload, decode};
use anyhow::{Result, bail, ensure};
use reqwest::{Client, Response, StatusCode};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::json;
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use uuid::Uuid;

const ENDPOINT: &str = "https://api.openai.com/v1/chat/completions";
const RESPONSE_LIMIT: usize = 32 * 1024;

pub(super) enum CloudProvider {
    Mock(MockProvider),
    OpenAi(OpenAi),
}

pub(super) struct MockProvider;

impl MockProvider {
    fn complete(&self, phase: Phase, count: usize) -> String {
        let order: Vec<_> = (0..count).collect();
        match phase {
            Phase::Plan => json!({"order":order}).to_string(),
            Phase::Compose => json!({"order":order, "presentation":"SummaryFirst"}).to_string(),
        }
    }
}

pub(super) struct OpenAi {
    client: Client,
    key: SecretString,
    retries: u8,
    attempts: AtomicU64,
    #[cfg(test)]
    pub(super) endpoint: String,
}

impl OpenAi {
    pub fn new(key: SecretString, timeout: Duration, retries: u8) -> Result<Self> {
        let secret = key.expose_secret();
        ensure!(
            (8..=512).contains(&secret.len()) && secret.bytes().all(|b| b.is_ascii_graphic()),
            "invalid API key"
        );
        let client = Client::builder()
            .no_proxy()
            .http1_only()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(timeout)
            .build()?;
        Ok(Self {
            client,
            key,
            retries,
            attempts: AtomicU64::new(0),
            #[cfg(test)]
            endpoint: ENDPOINT.into(),
        })
    }

    fn destination(&self) -> &str {
        #[cfg(test)]
        return &self.endpoint;
        #[cfg(not(test))]
        ENDPOINT
    }
}

impl CloudProvider {
    pub fn attempts(&self) -> u64 {
        match self {
            Self::Mock(_) => 0,
            Self::OpenAi(remote) => remote.attempts.load(Ordering::Relaxed),
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Mock(_) => "mock",
            Self::OpenAi(_) => "openai",
        }
    }

    pub async fn complete(
        &self,
        journal: &Journal,
        id: Uuid,
        body: &ValidatedPayload,
        phase: Phase,
        count: usize,
    ) -> Result<String> {
        let remote = match self {
            Self::Mock(mock) => return Ok(mock.complete(phase, count)),
            Self::OpenAi(remote) => remote,
        };
        let key = remote.key.expose_secret();
        if body.text().contains(key) {
            journal.blocked(id).await?;
            bail!("forbidden payload");
        }
        let destination = remote.destination();
        for attempt in 0..=remote.retries {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_millis(250 * u64::from(attempt))).await;
            }
            let request = remote
                .client
                .post(destination)
                .bearer_auth(key)
                .header("Content-Type", "application/json")
                .body(body.text().to_owned());
            journal.record(id, self.name(), destination, body).await?;
            remote.attempts.fetch_add(1, Ordering::Relaxed);
            let result = request.send().await;
            match result {
                Ok(response) if response.status() == StatusCode::OK => return read(response).await,
                Ok(response)
                    if response.status().is_server_error()
                        || matches!(
                            response.status(),
                            StatusCode::TOO_MANY_REQUESTS | StatusCode::REQUEST_TIMEOUT
                        ) =>
                {
                    continue;
                }
                Err(error) if error.is_connect() || error.is_timeout() => continue,
                _ => bail!("provider request rejected"),
            }
        }
        bail!("provider unavailable")
    }
}

#[derive(Deserialize)]
struct CloudResponse {
    choices: [Choice; 1],
}
#[derive(Deserialize)]
struct Choice {
    finish_reason: String,
    message: Message,
}
#[derive(Deserialize)]
struct Message {
    role: String,
    content: String,
    refusal: Option<String>,
    tool_calls: Option<serde_json::Value>,
    function_call: Option<serde_json::Value>,
}

async fn read(mut response: Response) -> Result<String> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| anyhow::anyhow!("provider read failed"))?
    {
        ensure!(
            bytes.len() + chunk.len() <= RESPONSE_LIMIT,
            "response too large"
        );
        bytes.extend_from_slice(&chunk);
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| anyhow::anyhow!("invalid response"))?;
    let CloudResponse { choices: [choice] } = decode(text)?;
    let msg = choice.message;
    ensure!(
        choice.finish_reason == "stop"
            && msg.role == "assistant"
            && msg.refusal.is_none()
            && msg.tool_calls.is_none()
            && msg.function_call.is_none(),
        "invalid completion"
    );
    Ok(msg.content)
}
