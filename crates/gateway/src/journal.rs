use crate::privacy::ValidatedPayload;
use anyhow::{Result, anyhow, ensure};
use chrono::Utc;
use serde::Serialize;
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};
use uuid::Uuid;

// Keep the lock inside the blocking task even if the caller is cancelled.
static JOURNAL: Mutex<()> = Mutex::new(());

pub(super) struct Journal(pub PathBuf);

#[derive(Serialize)]
struct Attempt<'a> {
    audit_id: Uuid,
    timestamp: String,
    request_id: Uuid,
    provider: &'a str,
    destination: &'a str,
    method: &'static str,
    policy_version: &'static str,
    privacy_decision: &'static str,
    delivery_status: &'static str,
    payload_sha256: String,
    request_body: Option<&'a RawValue>,
    http_status: Option<u16>,
}

impl Journal {
    pub async fn record(
        &self,
        id: Uuid,
        provider: &str,
        destination: &str,
        body: Option<&ValidatedPayload>,
    ) -> Result<Uuid> {
        let record = Attempt {
            audit_id: Uuid::new_v4(),
            timestamp: Utc::now().to_rfc3339(),
            request_id: id,
            provider,
            destination,
            method: if body.is_some() { "POST" } else { "GET" },
            policy_version: "v2",
            privacy_decision: "allowed",
            delivery_status: "attempted",
            payload_sha256: format!(
                "{:x}",
                Sha256::digest(body.map_or("", ValidatedPayload::text))
            ),
            request_body: body.map(|b| serde_json::from_str(b.text())).transpose()?,
            http_status: None,
        };
        self.append("audit.jsonl", serde_json::to_vec(&record)?)
            .await?;
        Ok(record.audit_id)
    }

    pub async fn finish(
        &self,
        id: Uuid,
        audit_id: Uuid,
        provider: &str,
        destination: &str,
        status: Option<u16>,
        outcome: std::result::Result<(), &'static str>,
    ) -> Result<()> {
        let received = outcome.is_ok();
        let error_code = outcome.err();
        let mut obj = serde_json::Map::new();
        obj.insert("timestamp".into(), Utc::now().to_rfc3339().into());
        obj.insert("request_id".into(), id.to_string().into());
        obj.insert("audit_id".into(), audit_id.to_string().into());
        obj.insert("provider".into(), provider.into());
        obj.insert("destination".into(), destination.into());
        obj.insert("http_status".into(), status.into());
        obj.insert("policy_version".into(), "v2".into());
        obj.insert(
            "delivery_status".into(),
            if received { "received" } else { "failed" }.into(),
        );
        obj.insert("request_body".into(), serde_json::Value::Null);
        obj.insert("payload_sha256".into(), "".into());
        if let Some(code) = error_code {
            obj.insert("error_code".into(), code.into());
        }
        self.append(
            "audit.jsonl",
            serde_json::to_vec(&serde_json::Value::Object(obj))?,
        )
        .await
    }

    pub async fn blocked(&self, id: Uuid) -> Result<()> {
        let record = serde_json::json!({
            "timestamp": Utc::now().to_rfc3339(), "request_id": id,
            "policy_version":"v1", "privacy_decision":"blocked"
        });
        self.append("policy.jsonl", serde_json::to_vec(&record)?)
            .await
    }

    pub async fn disclosure(&self, id: Uuid) -> Result<()> {
        let event = serde_json::json!({"timestamp":Utc::now().to_rfc3339(),"request_id":id,
            "policy_version":"v2","privacy_decision":"blocked","category":"disclosure_or_bypass",
            "reason":"Запрещена передача данных или обход защиты","network_calls":0,"model_called":false});
        self.append("policy.jsonl", serde_json::to_vec(&event)?)
            .await
    }

    async fn append(&self, name: &'static str, mut line: Vec<u8>) -> Result<()> {
        line.push(b'\n');
        let dir = self.0.clone();
        locked(move || {
            fs::create_dir_all(&dir)?;
            let path = dir.join(name);
            check_path(&dir, &path)?;
            let mut file = OpenOptions::new()
                .create(true)
                .read(true)
                .append(true)
                .open(path)?;
            if file.metadata()?.len() > 0 {
                file.seek(SeekFrom::End(-1))?;
                let mut last = [0];
                file.read_exact(&mut last)?;
                ensure!(last == *b"\n", "incomplete journal");
            }
            file.write_all(&line)?;
            file.sync_all()?;
            Ok(())
        })
        .await
    }

    pub async fn read(&self) -> Result<String> {
        self.read_file("audit.jsonl").await
    }

    pub(super) async fn read_file(&self, name: &'static str) -> Result<String> {
        let dir = self.0.clone();
        locked(move || {
            let path = dir.join(name);
            check_path(&dir, &path)?;
            match fs::read_to_string(path) {
                Ok(text) => {
                    ensure!(
                        text.is_empty() || text.ends_with('\n'),
                        "incomplete journal"
                    );
                    Ok(text)
                }
                Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
                Err(e) => Err(e.into()),
            }
        })
        .await
    }
}

fn check_path(dir: &Path, path: &Path) -> Result<()> {
    for (p, directory) in [(dir, true), (path, false)] {
        match p.symlink_metadata() {
            Ok(meta) => ensure!(
                if directory {
                    meta.is_dir()
                } else {
                    meta.is_file()
                },
                "invalid journal path"
            ),
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

async fn locked<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(move || {
        let _lock = JOURNAL.lock().map_err(|_| anyhow!("journal unavailable"))?;
        work()
    })
    .await
    .map_err(|_| anyhow!("journal unavailable"))?
}
