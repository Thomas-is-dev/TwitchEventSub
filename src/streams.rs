use crate::config::Subscription;
use anyhow::{Context, Result};
use serde::Deserialize;
use std::collections::{BTreeSet, HashSet};

pub const API_URL: &str = "https://api.twitch.tv/helix/streams";

#[derive(Deserialize)]
struct Response {
    data: Vec<Stream>,
}

#[derive(Deserialize)]
struct Stream {
    user_login: String,
}

pub async fn initial_states(
    http: &reqwest::Client,
    url: &str,
    token: &str,
    client_id: &str,
    wanted: &[Subscription],
) -> Result<Vec<(String, bool)>> {
    let names: Vec<_> = wanted
        .iter()
        .map(|subscription| subscription.username.to_ascii_lowercase())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut online = HashSet::new();
    for chunk in names.chunks(100) {
        let query: Vec<_> = chunk.iter().map(|name| ("user_login", name)).collect();
        let response = http
            .get(url)
            .bearer_auth(token)
            .header("Client-Id", client_id)
            .query(&query)
            .query(&[("first", "100")])
            .send()
            .await
            .context(tr!(streams_lookup_failed))?
            .error_for_status()
            .context(tr!(streams_lookup_failed))?
            .json::<Response>()
            .await
            .context(tr!(streams_lookup_failed))?;
        online.extend(
            response
                .data
                .into_iter()
                .map(|stream| stream.user_login.to_ascii_lowercase()),
        );
    }
    Ok(names
        .into_iter()
        .map(|name| {
            let is_online = online.contains(&name);
            (name, is_online)
        })
        .collect())
}

#[cfg(test)]
#[path = "../tests/unit/streams.rs"]
mod tests;
