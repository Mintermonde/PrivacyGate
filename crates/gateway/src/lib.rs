#![forbid(unsafe_code)]

mod journal;
mod privacy;
mod provider;

use anyhow::{Result, anyhow, bail, ensure};
use engine::Operation;
use journal::Journal;
use privacy::{Model, Phase, ValidatedPayload};
use provider::{CloudProvider, MockProvider, OpenAi};
use secrecy::SecretString;
use serde::Deserialize;
use std::{env, time::Duration};
use uuid::Uuid;

pub struct Gateway {
    provider: CloudProvider,
    model: Model,
    journal: Journal,
    min_group: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presentation {
    SummaryFirst,
    TableFirst,
    Steps,
}

impl<'de> Deserialize<'de> for Presentation {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        match value.as_str() {
            "SummaryFirst" => Ok(Self::SummaryFirst),
            "TableFirst" => Ok(Self::TableFirst),
            "Steps" => Ok(Self::Steps),
            other => Err(serde::de::Error::unknown_variant(
                other,
                &["SummaryFirst", "TableFirst", "Steps"],
            )),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Composition {
    pub order: Vec<usize>,
    pub presentation: Presentation,
}

fn setting(name: &str, default: &str) -> Result<String> {
    match env::var(name) {
        Ok(value) => Ok(value),
        Err(env::VarError::NotPresent) => Ok(default.into()),
        Err(_) => bail!("invalid gateway setting"),
    }
}

impl Gateway {
    pub fn from_env() -> Result<Self> {
        let min_group = setting("PRIVACY_MIN_GROUP", "5")?.parse()?;
        ensure!(min_group >= 2, "invalid privacy threshold");
        let model = Model::parse(&setting("CLOUD_MODEL", "gpt-4.1-mini")?)?;
        let base = setting("CLOUD_BASE_URL", "https://api.openai.com/v1")?;
        ensure!(
            base == "https://api.openai.com/v1",
            "destination not allowed"
        );
        let timeout: u64 = setting("CLOUD_TIMEOUT_SECONDS", "20")?.parse()?;
        let retries: u8 = setting("CLOUD_MAX_RETRIES", "0")?.parse()?;
        ensure!(
            (1..=60).contains(&timeout) && retries <= 2,
            "invalid gateway limits"
        );
        let provider = match setting("CLOUD_PROVIDER", "mock")?.as_str() {
            "mock" => CloudProvider::Mock(MockProvider),
            "openai" => {
                let key = SecretString::from(setting("CLOUD_API_KEY", "")?);
                CloudProvider::OpenAi(OpenAi::new(key, Duration::from_secs(timeout), retries)?)
            }
            _ => bail!("unknown cloud provider"),
        };
        Ok(Self {
            provider,
            model,
            journal: Journal(".private".into()),
            min_group,
        })
    }

    pub fn provider(&self) -> &str {
        self.provider.name()
    }
    pub fn attempts(&self) -> u64 {
        self.provider.attempts()
    }
    pub fn min_group(&self) -> usize {
        self.min_group
    }

    pub async fn audit(&self) -> Result<String> {
        self.journal.read().await
    }

    pub async fn blocked(&self, id: Uuid) -> Result<()> {
        self.journal.blocked(id).await
    }

    async fn request(&self, id: Uuid, phase: Phase, ops: &[Operation]) -> Result<String> {
        let payload = match ValidatedPayload::new(self.model, phase, ops) {
            Ok(payload) => payload,
            Err(error) => {
                self.blocked(id).await?;
                return Err(error);
            }
        };
        self.provider
            .complete(&self.journal, id, &payload, phase, ops.len())
            .await
    }

    pub async fn plan(&self, id: Uuid, candidates: &[Operation]) -> Result<Vec<Operation>> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Plan {
            order: Vec<usize>,
        }
        let content = self.request(id, Phase::Plan, candidates).await?;
        let Plan { order } = decode(&content)?;
        permutation(order.iter().copied(), candidates.len())?;
        Ok(order.into_iter().map(|i| candidates[i]).collect())
    }

    pub async fn compose_answer(&self, id: Uuid, ops: &[Operation]) -> Result<Composition> {
        let content = self.request(id, Phase::Compose, ops).await?;
        let answer: Composition = decode(&content)?;
        permutation(answer.order.iter().copied(), ops.len())?;
        Ok(answer)
    }

    pub async fn compose(&self, id: Uuid, ops: &[Operation]) -> Result<Vec<usize>> {
        Ok(self.compose_answer(id, ops).await?.order)
    }
}

fn decode<T: serde::de::DeserializeOwned>(content: &str) -> Result<T> {
    ensure!(
        content.trim_start().starts_with('{'),
        "invalid provider object"
    );
    serde_json::from_str(content).map_err(|_| anyhow!("invalid provider content"))
}

fn permutation(indices: impl Iterator<Item = usize>, count: usize) -> Result<()> {
    let mut seen = vec![false; count];
    for i in indices {
        ensure!(i < count && !seen[i], "invalid reference");
        seen[i] = true;
    }
    ensure!(seen.into_iter().all(|flag| flag), "missing reference");
    Ok(())
}

#[cfg(test)]
mod tests;
