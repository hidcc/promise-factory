//! Cloudflare Access の署名つきの札 (JWT) を検証する。
//! PF_ACCESS_TEAM (例: example.cloudflareaccess.com) と PF_ACCESS_AUD (アプリの AUD) があるときだけ有効。

use anyhow::{anyhow, bail, Result};
use jsonwebtoken::{decode, decode_header, Algorithm, DecodingKey, Validation};
use serde::Deserialize;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

pub struct Access {
    team: String,
    aud: String,
    keys: RwLock<Option<(Instant, Vec<(String, DecodingKey)>)>>,
}

#[derive(Deserialize)]
struct Claims {
    email: String,
}

impl Access {
    pub fn from_env() -> Option<Access> {
        let team = std::env::var("PF_ACCESS_TEAM").ok().filter(|s| !s.is_empty())?;
        let aud = std::env::var("PF_ACCESS_AUD").ok().filter(|s| !s.is_empty())?;
        Some(Access { team, aud, keys: RwLock::new(None) })
    }

    async fn key(&self, kid: &str, refresh: bool) -> Result<DecodingKey> {
        if !refresh {
            if let Some((at, keys)) = &*self.keys.read().await {
                if at.elapsed() < Duration::from_secs(3600) {
                    if let Some((_, k)) = keys.iter().find(|(id, _)| id == kid) {
                        return Ok(k.clone());
                    }
                }
            }
        }
        let certs: serde_json::Value = reqwest::Client::new().get(format!("https://{}/cdn-cgi/access/certs", self.team)).timeout(Duration::from_secs(10)).send().await?.json().await?;
        let mut keys = Vec::new();
        for k in certs["keys"].as_array().cloned().unwrap_or_default() {
            if let (Some(id), Some(n), Some(e)) = (k["kid"].as_str(), k["n"].as_str(), k["e"].as_str()) {
                keys.push((id.to_string(), DecodingKey::from_rsa_components(n, e)?));
            }
        }
        let found = keys.iter().find(|(id, _)| id == kid).map(|(_, k)| k.clone());
        *self.keys.write().await = Some((Instant::now(), keys));
        found.ok_or(anyhow!("署名の鍵が見つかりません"))
    }

    /// 札を検証して、ログインした人のメールを返す
    pub async fn verify(&self, token: &str) -> Result<String> {
        let kid = decode_header(token)?.kid.ok_or(anyhow!("札に鍵の番号がありません"))?;
        let key = match self.key(&kid, false).await {
            Ok(k) => k,
            Err(_) => self.key(&kid, true).await?,
        };
        let mut v = Validation::new(Algorithm::RS256);
        v.set_audience(&[&self.aud]);
        v.set_issuer(&[format!("https://{}", self.team)]);
        let data = decode::<Claims>(token, &key, &v)?;
        if data.claims.email.is_empty() {
            bail!("札にメールがありません");
        }
        Ok(data.claims.email.to_lowercase())
    }
}
