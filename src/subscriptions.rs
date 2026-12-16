use crate::config::Subscription;
use anyhow::{Context, Result};
use reqwest::Client;
use serde::Deserialize;
use serde_json::json;

pub(crate) const API_URL: &str = "https://api.twitch.tv/helix/eventsub/subscriptions";
pub(crate) const VALIDATE_URL: &str = "https://id.twitch.tv/oauth2/validate";

#[derive(Debug)]
struct TransientFailure;

pub(crate) fn transient_http(status: reqwest::StatusCode) -> Option<anyhow::Error> {
    (status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS)
        .then(|| anyhow::Error::new(TransientFailure))
}

impl std::fmt::Display for TransientFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Temporary Twitch or network failure")
    }
}

impl std::error::Error for TransientFailure {}

pub(crate) fn is_transient(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause.is::<TransientFailure>()
            || cause.downcast_ref::<reqwest::Error>().is_some_and(|error| {
                error.is_connect() || error.is_timeout() || error.is_body() || error.is_request()
            })
    })
}

#[derive(Debug)]
pub struct InvalidAccessToken;

impl std::fmt::Display for InvalidAccessToken {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(tr!(invalid_access_token))
    }
}

impl std::error::Error for InvalidAccessToken {}

#[derive(Deserialize)]
struct TokenInfo {
    client_id: String,
    user_id: Option<String>,
}

impl TokenInfo {
    fn user_id_for_client(self, client_id: &str) -> Result<String> {
        anyhow::ensure!(self.client_id == client_id, "{}", tr!(client_id_mismatch));
        self.user_id
            .filter(|id| !id.is_empty())
            .context(tr!(user_token_required))
    }
}

pub(crate) async fn validate_token_with_url(
    client: &Client,
    token: &str,
    client_id: &str,
    validate_url: &str,
) -> Result<String> {
    let response = client
        .get(validate_url)
        .bearer_auth(token)
        .send()
        .await
        .context(tr!(unable_to_validate_the_twitch_token))?;
    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(InvalidAccessToken.into());
    }
    if let Some(error) = transient_http(status) {
        return Err(error.context(tr!(twitch_token_validation_http, status)));
    }
    if !status.is_success() {
        anyhow::bail!("{}", tr!(twitch_token_validation_http, status));
    }
    let info: TokenInfo = response
        .json()
        .await
        .context(tr!(invalid_twitch_token_validation_response))?;
    info.user_id_for_client(client_id)
}

pub(crate) async fn subscribe(
    client: &Client,
    api_url: &str,
    token: &str,
    session_id: &str,
    client_id: &str,
    subscription: &Subscription,
) -> Result<()> {
    let event_type = &subscription.event_type;
    let username = &subscription.username;
    let response = client
        .post(api_url)
        .bearer_auth(token)
        .header("Client-Id", client_id)
        .json(&json!({
            "type": event_type,
            "version": subscription.version,
            "condition": subscription.condition,
            "transport": {
                "method": "websocket",
                "session_id": session_id
            }
        }))
        .send()
        .await
        .with_context(|| tr!(twitch_request_failed, username, event_type))?;

    let status = response.status();
    let body = response.text().await?;

    if !status.is_success() {
        if let Some(error) = transient_http(status) {
            return Err(error.context(format!(
                "{username} / {event_type} : HTTP {status} - {body}"
            )));
        }
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            anyhow::bail!(
                "{}",
                tr!(subscription_forbidden, username, event_type, status, body)
            );
        }
        anyhow::bail!("{username} / {event_type} : HTTP {status} - {body}");
    }

    console_out!("{} {username} / {event_type}", tr!(subscribed));
    Ok(())
}

#[cfg(test)]
#[path = "../tests/unit/subscriptions.rs"]
mod tests;
