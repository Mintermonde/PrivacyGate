//! Desktop provider storage. Only configurations explicitly submitted through
//! the UI are saved. API responses never contain this representation.
use anyhow::Result;
use gateway::{Gateway, GatewayConfig};
use std::path::PathBuf;

#[derive(Default)]
pub struct Store(pub PathBuf);

#[cfg(windows)]
mod windows {
    use super::*;
    use secrecy::{ExposeSecret, SecretString};
    use serde::{Deserialize, Serialize};
    use std::{
        fs,
        io::{ErrorKind, Write},
    };
    use uuid::Uuid;
    use windows_dpapi::{Scope, decrypt_data, encrypt_data};
    use zeroize::{ZeroizeOnDrop, Zeroizing};

    const DOMAIN: &[u8] = b"PrivacyGate/providers/v1";

    #[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
    struct Identity {
        provider: String,
        model: String,
        url: String,
    }

    impl Identity {
        fn from_gateway(gateway: &Gateway) -> Self {
            let status = gateway.status();
            Self {
                provider: status.provider,
                model: status.model,
                url: status.base_url,
            }
        }
    }

    #[derive(Serialize, Deserialize, ZeroizeOnDrop)]
    struct Profile {
        #[zeroize(skip)]
        id: Identity,
        key: Option<String>,
        timeout_secs: u64,
        retries: u8,
        temperature_zero: bool,
        approved: bool,
        #[zeroize(skip)]
        #[serde(default)]
        routing: gateway::registry::RoutingOptions,
    }

    impl Profile {
        fn config(&self, min_group: usize) -> GatewayConfig {
            GatewayConfig {
                provider_id: self.id.provider.clone(),
                base_url: Some(self.id.url.clone()),
                model: Some(self.id.model.clone()),
                api_key: self.key.clone().map(SecretString::from),
                min_group,
                timeout_secs: self.timeout_secs,
                retries: self.retries,
                temperature_zero: self.temperature_zero,
                custom_admin_approved: self.approved,
                routing: self.routing.clone(),
            }
        }
    }

    #[derive(Default, Serialize, Deserialize)]
    struct Vault {
        active: Option<Identity>,
        profiles: Vec<Profile>,
    }

    impl Store {
        fn read(&self) -> Result<Vault> {
            let encrypted = match fs::read(&self.0) {
                Ok(bytes) => bytes,
                Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vault::default()),
                Err(err) => return Err(err.into()),
            };
            let plain = Zeroizing::new(decrypt_data(&encrypted, Scope::User, Some(DOMAIN))?);
            Ok(serde_json::from_slice(&plain)?)
        }

        fn write(&self, vault: &Vault) -> Result<()> {
            let plain = Zeroizing::new(serde_json::to_vec(vault)?);
            let encrypted = encrypt_data(&plain, Scope::User, Some(DOMAIN))?;
            let temp = self.0.with_extension(Uuid::new_v4().to_string());
            let mut file = fs::File::create_new(&temp)?;
            let result = (|| {
                file.write_all(&encrypted)?;
                file.sync_all()?;
                drop(file);
                fs::rename(&temp, &self.0)
            })();
            if result.is_err() {
                let _ = fs::remove_file(temp);
            }
            Ok(result?)
        }

        pub fn reuse_key(&self, cfg: &mut GatewayConfig) -> Result<()> {
            let Some(provider) = gateway::registry::find_profile(&cfg.provider_id) else {
                return Ok(());
            };
            if cfg.api_key.is_some() || !provider.requires_api_key {
                return Ok(());
            }
            let url = cfg
                .base_url
                .as_deref()
                .unwrap_or(provider.base_url)
                .trim_end_matches('/');
            let name = cfg.model.as_deref().unwrap_or(provider.default_model);
            let vault = self.read()?;
            if let Some(record) = vault
                .profiles
                .iter()
                .find(|p| {
                    p.id.provider == cfg.provider_id
                        && p.id.url.trim_end_matches('/') == url
                        && p.id.model == name
                })
                .or_else(|| {
                    vault.profiles.iter().find(|p| {
                        p.id.provider == cfg.provider_id
                            && p.id.url.trim_end_matches('/') == url
                            && p.key.is_some()
                    })
                })
            {
                cfg.api_key = record.key.clone().map(SecretString::from);
            }
            Ok(())
        }

        pub fn select(&self, next: &Gateway, cfg: Option<&GatewayConfig>) -> Result<()> {
            let mut vault = self.read()?;
            let id = Identity::from_gateway(next);
            if let Some(cfg) = cfg {
                vault.profiles.retain(|p| p.id != id);
                vault.profiles.push(Profile {
                    id: id.clone(),
                    key: cfg.api_key.as_ref().map(|k| k.expose_secret().to_owned()),
                    timeout_secs: cfg.timeout_secs,
                    retries: cfg.retries,
                    temperature_zero: cfg.temperature_zero,
                    approved: cfg.custom_admin_approved,
                    routing: cfg.routing.clone(),
                });
            }
            vault.active = Some(id);
            self.write(&vault)
        }

        pub async fn restore(&self, mut active: Gateway) -> (Gateway, Vec<Gateway>, bool) {
            let mut saved = Vec::new();
            let Ok(vault) = self.read() else {
                return (active, saved, true);
            };
            let mut failed = false;
            for profile in &vault.profiles {
                let cfg = profile.config(active.min_group());
                let Ok(next) = Gateway::restore(cfg).await else {
                    failed = true;
                    continue;
                };
                if super::super::same_model(&active, &next) {
                    active = next;
                } else {
                    saved.push(next);
                }
            }
            if let Some(other) = saved
                .iter_mut()
                .find(|g| Some(Identity::from_gateway(g)) == vault.active)
            {
                std::mem::swap(&mut active, other);
            }
            (active, saved, failed)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[tokio::test]
        async fn encrypted_roundtrip_switch_and_corruption() {
            fs::create_dir_all(".private").unwrap();
            let store = Store(PathBuf::from(".private").join(Uuid::new_v4().to_string()));
            let profile = Profile {
                id: Identity {
                    provider: "mock".into(),
                    model: "mock-v1".into(),
                    url: "mock://local".into(),
                },
                key: None,
                timeout_secs: 5,
                retries: 0,
                temperature_zero: true,
                approved: false,
                routing: Default::default(),
            };
            let mock = Gateway::from_config(profile.config(5)).await.unwrap();
            let mut cfg = profile.config(5);
            cfg.provider_id = "ollama".into();
            cfg.model = Some("qwen3:8b".into());
            cfg.base_url = Some("http://127.0.0.1:11434/v1".into());
            let local = mock.reconfigure(cfg.clone()).await.unwrap();
            store.select(&local, Some(&cfg)).unwrap();
            let (current, others, failed) = store.restore(mock).await;
            assert!(!failed);
            assert_eq!(current.provider(), "ollama");
            assert_eq!(others[0].provider(), "mock");
            store.select(&others[0], None).unwrap();
            let (active, saved, failed) = store
                .restore(Gateway::from_config(profile.config(5)).await.unwrap())
                .await;
            assert!(!failed);
            assert_eq!(active.provider(), "mock");
            assert_eq!(saved.len(), 1);
            let secret = Uuid::new_v4().to_string();
            let mut vault = store.read().unwrap();
            vault.profiles[0].key = Some(secret.clone());
            store.write(&vault).unwrap();
            let mut bytes = fs::read(&store.0).unwrap();
            assert!(
                !bytes
                    .windows(secret.len())
                    .any(|data| data == secret.as_bytes())
            );
            assert!(store.read().unwrap().profiles[0].key.as_ref() == Some(&secret));
            bytes[0] ^= 1;
            fs::write(&store.0, &bytes).unwrap();
            assert!(store.select(&active, None).is_err());
            assert!(fs::read(&store.0).unwrap() == bytes);
            fs::remove_file(&store.0).unwrap();
        }
    }
}

#[cfg(not(windows))]
impl Store {
    pub fn reuse_key(&self, _: &mut GatewayConfig) -> Result<()> {
        Ok(())
    }
    pub fn select(&self, _: &Gateway, _: Option<&GatewayConfig>) -> Result<()> {
        Ok(())
    }
    pub async fn restore(&self, active: Gateway) -> (Gateway, Vec<Gateway>, bool) {
        (active, Vec::new(), false)
    }
}
