use std::path::Path;
#[cfg(any(test, not(windows)))]
use std::path::PathBuf;

use anyhow::{Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};

use crate::subscriptions::{self, InvalidAccessToken};

const TOKEN_URL: &str = "https://id.twitch.tv/oauth2/token";
const TOKEN_FILE: &str = ".twitch-tokens.json";

#[derive(Serialize, Deserialize)]
struct StoredTokens {
    client_id: String,
    source_refresh_token: String,
    access_token: String,
    refresh_token: String,
}

#[derive(Deserialize)]
struct RefreshResponse {
    access_token: String,
    refresh_token: String,
}

enum TokenStore {
    #[cfg(any(test, not(windows)))]
    File(PathBuf),
    #[cfg(windows)]
    CredentialManager(String),
}

pub struct Auth {
    client_id: String,
    access_token: String,
    source_refresh_token: Option<String>,
    refresh_token: Option<String>,
    client_secret: Option<String>,
    store: TokenStore,
    refreshed_since_validation: bool,
}

impl Auth {
    pub fn from_env(client_id: String, access_token: String) -> Result<Self> {
        let refresh_token = std::env::var("TWITCH_REFRESH_TOKEN")
            .ok()
            .filter(|value| !value.is_empty());
        let client_secret = std::env::var("TWITCH_CLIENT_SECRET")
            .ok()
            .filter(|value| !value.is_empty());
        #[cfg(windows)]
        let store = TokenStore::CredentialManager(client_id.clone());
        #[cfg(not(windows))]
        let store = TokenStore::File(TOKEN_FILE.into());
        Self::with_store(client_id, access_token, refresh_token, client_secret, store)
    }

    #[cfg(test)]
    pub(crate) fn new(
        client_id: String,
        access_token: String,
        source_refresh_token: Option<String>,
        client_secret: Option<String>,
        path: PathBuf,
    ) -> Result<Self> {
        Self::with_store(
            client_id,
            access_token,
            source_refresh_token,
            client_secret,
            TokenStore::File(path),
        )
    }

    fn with_store(
        client_id: String,
        mut access_token: String,
        source_refresh_token: Option<String>,
        client_secret: Option<String>,
        store: TokenStore,
    ) -> Result<Self> {
        let mut refresh_token = source_refresh_token.clone();
        if let Some(source) = &source_refresh_token
            && let Some(stored) = store.load(source, &client_id)?
            && stored.client_id == client_id
            && (stored.source_refresh_token == *source || stored.refresh_token == *source)
        {
            access_token = stored.access_token;
            refresh_token = Some(stored.refresh_token);
        }
        Ok(Self {
            client_id,
            access_token,
            source_refresh_token,
            refresh_token,
            client_secret,
            store,
            refreshed_since_validation: false,
        })
    }

    pub fn access_token(&self) -> &str {
        &self.access_token
    }

    pub async fn validate(&mut self, client: &Client) -> Result<(String, bool)> {
        self.validate_with_urls(client, subscriptions::VALIDATE_URL, TOKEN_URL)
            .await
    }

    async fn validate_with_urls(
        &mut self,
        client: &Client,
        validate_url: &str,
        token_url: &str,
    ) -> Result<(String, bool)> {
        match subscriptions::validate_token_with_url(
            client,
            &self.access_token,
            &self.client_id,
            validate_url,
        )
        .await
        {
            Ok(user_id) => Ok((
                user_id,
                std::mem::take(&mut self.refreshed_since_validation),
            )),
            Err(error) if error.is::<InvalidAccessToken>() && self.refresh_token.is_some() => {
                self.refresh(client, token_url).await?;
                let user_id = subscriptions::validate_token_with_url(
                    client,
                    &self.access_token,
                    &self.client_id,
                    validate_url,
                )
                .await
                .context(tr!(new_token_validation_failed))?;
                Ok((
                    user_id,
                    std::mem::take(&mut self.refreshed_since_validation),
                ))
            }
            Err(error) => Err(error),
        }
    }

    async fn refresh(&mut self, client: &Client, url: &str) -> Result<()> {
        let refresh_token = self
            .refresh_token
            .as_deref()
            .context(tr!(refresh_token_missing))?;
        let mut form = vec![
            ("grant_type", "refresh_token"),
            ("client_id", self.client_id.as_str()),
            ("refresh_token", refresh_token),
        ];
        if let Some(secret) = &self.client_secret {
            form.push(("client_secret", secret));
        }
        let response = client
            .post(url)
            .form(&form)
            .send()
            .await
            .context(tr!(unable_to_contact_twitch_to_refresh_the_token))?;
        let status = response.status();
        if let Some(error) = subscriptions::transient_http(status) {
            return Err(error.context(tr!(refresh_rejected, status)));
        }
        anyhow::ensure!(status.is_success(), "{}", tr!(refresh_rejected, status));
        let tokens: RefreshResponse = response
            .json()
            .await
            .context(tr!(invalid_twitch_token_refresh_response))?;
        anyhow::ensure!(
            !tokens.access_token.is_empty() && !tokens.refresh_token.is_empty(),
            "{}",
            tr!(refresh_response_missing_tokens)
        );
        let stored = StoredTokens {
            client_id: self.client_id.clone(),
            source_refresh_token: self
                .source_refresh_token
                .clone()
                .context(tr!(initial_refresh_token_missing))?,
            access_token: tokens.access_token,
            refresh_token: tokens.refresh_token,
        };
        self.store.save(&stored).context(tr!(token_save_failed))?;
        self.access_token = stored.access_token;
        self.refresh_token = Some(stored.refresh_token);
        self.refreshed_since_validation = true;
        console_out!("{}", tr!(auth_token_refreshed));
        Ok(())
    }
}

impl TokenStore {
    fn load(&self, _source: &str, _client_id: &str) -> Result<Option<StoredTokens>> {
        match self {
            #[cfg(any(test, not(windows)))]
            Self::File(path) => read_tokens(path),
            #[cfg(windows)]
            Self::CredentialManager(account) => {
                self.load_credential(account, _source, _client_id, Path::new(TOKEN_FILE))
            }
        }
    }

    #[cfg(windows)]
    fn load_credential(
        &self,
        account: &str,
        source: &str,
        client_id: &str,
        legacy_path: &Path,
    ) -> Result<Option<StoredTokens>> {
        let entry = keyring::Entry::new("twitch-events", account)?;
        match entry.get_password() {
            Ok(text) => {
                let tokens: StoredTokens =
                    serde_json::from_str(&text).context(tr!(invalid_refreshed_token_file))?;
                if remove_matching_legacy_file(legacy_path, source, client_id, &tokens)? {
                    console_out!("{}", tr!(legacy_tokens_migrated));
                }
                Ok(Some(tokens))
            }
            Err(keyring::Error::NoEntry) => {
                let stored = read_tokens(legacy_path)?;
                if let Some(tokens) = &stored
                    && tokens.client_id == client_id
                    && (tokens.source_refresh_token == source || tokens.refresh_token == source)
                {
                    self.save(tokens)?;
                    remove_matching_legacy_file(legacy_path, source, client_id, tokens)?;
                    console_out!("{}", tr!(legacy_tokens_migrated));
                }
                Ok(stored)
            }
            Err(error) => Err(error).context(tr!(unable_to_read_refreshed_tokens)),
        }
    }

    fn save(&self, tokens: &StoredTokens) -> Result<()> {
        match self {
            #[cfg(any(test, not(windows)))]
            Self::File(path) => save_tokens(path, tokens),
            #[cfg(windows)]
            Self::CredentialManager(account) => {
                let entry = keyring::Entry::new("twitch-events", account)?;
                let value =
                    serde_json::to_string(tokens).context(tr!(unable_to_serialize_tokens))?;
                entry.set_password(&value)?;
                anyhow::ensure!(entry.get_password()? == value, "{}", tr!(token_save_failed));
                Ok(())
            }
        }
    }
}

#[cfg(windows)]
fn remove_matching_legacy_file(
    path: &Path,
    source: &str,
    client_id: &str,
    stored: &StoredTokens,
) -> Result<bool> {
    let Some(legacy) = read_tokens(path)? else {
        return Ok(false);
    };
    if stored.client_id != client_id
        || (stored.source_refresh_token != source && stored.refresh_token != source)
        || legacy.client_id != client_id
        || (legacy.source_refresh_token != source && legacy.refresh_token != source)
    {
        return Ok(false);
    }

    std::fs::remove_file(path).context(tr!(unable_to_remove_migrated_token_file))?;
    Ok(true)
}

fn read_tokens(path: &Path) -> Result<Option<StoredTokens>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(
            serde_json::from_slice(&bytes).context(tr!(invalid_refreshed_token_file))?,
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).context(tr!(unable_to_read_refreshed_tokens)),
    }
}

#[cfg(any(test, not(windows)))]
fn save_tokens(path: &Path, tokens: &StoredTokens) -> Result<()> {
    use std::io::Write;

    let bytes = serde_json::to_vec(tokens).context(tr!(unable_to_serialize_tokens))?;
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&temporary)
        .context(tr!(unable_to_create_temporary_token_file))?;
    let result = (|| -> Result<()> {
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, path)?;
        Ok(())
    })();
    if result.is_err() && temporary.exists() {
        std::fs::remove_file(&temporary).context(tr!(unable_to_delete_temporary_token_file))?;
    }
    result
}

#[cfg(test)]
#[path = "../tests/unit/auth.rs"]
mod tests;
