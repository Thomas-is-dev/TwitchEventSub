use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result};
use reqwest::Client;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::event_catalog::{Condition, EVENTS, Visibility};

const USERS_URL: &str = "https://api.twitch.tv/helix/users";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub channels: Vec<Channel>,
    #[serde(default)]
    pub ignored_users: Vec<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ConfigFile {
    Settings(Settings),
    Legacy(Vec<Channel>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Channel {
    username: String,
    events: EventSelection,
    #[serde(default)]
    exclude_events: Vec<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum EventSelection {
    Single(String),
    List(Vec<Event>),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Event {
    Named(String),
    Custom(CustomEvent),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CustomEvent {
    #[serde(rename = "type")]
    event_type: String,
    version: String,
    condition: Value,
}

#[derive(Clone)]
pub struct Subscription {
    pub username: String,
    pub event_type: String,
    pub version: String,
    pub condition: Value,
}

pub struct ResolvedSubscriptions {
    pub subscriptions: Vec<Subscription>,
    pub missing_usernames: Vec<String>,
}

#[derive(Deserialize)]
struct UsersResponse {
    data: Vec<User>,
}

#[derive(Deserialize)]
struct User {
    id: String,
    login: String,
}

pub fn load(path: &Path) -> Result<Settings> {
    let text =
        std::fs::read_to_string(path).with_context(|| tr!(unable_to_read, path.display()))?;
    let file = serde_json::from_str(&text).with_context(|| tr!(invalid_json_in, path.display()))?;
    parse(file)
}

fn parse(file: ConfigFile) -> Result<Settings> {
    let mut settings = match file {
        ConfigFile::Settings(settings) => settings,
        ConfigFile::Legacy(channels) => Settings {
            channels,
            ignored_users: Vec::new(),
        },
    };
    anyhow::ensure!(
        !settings.channels.is_empty(),
        "{}",
        tr!(the_channel_list_is_empty)
    );
    for login in &mut settings.ignored_users {
        *login = login.trim().to_ascii_lowercase();
        anyhow::ensure!(!login.is_empty(), "{}", tr!(empty_ignored_username));
    }
    let mut usernames = HashSet::new();
    for channel in &mut settings.channels {
        channel.username = channel.username.trim().to_ascii_lowercase();
        anyhow::ensure!(
            !channel.username.is_empty(),
            "{}",
            tr!(empty_username_in_configuration)
        );
        anyhow::ensure!(
            usernames.insert(channel.username.clone()),
            "{}",
            tr!(duplicate_username, channel.username)
        );
        anyhow::ensure!(
            !matches!(&channel.events, EventSelection::List(events) if events.is_empty()),
            "{}",
            tr!(no_events_configured_for, channel.username)
        );
    }
    Ok(settings)
}

pub async fn resolve(
    client: &Client,
    token: &str,
    client_id: &str,
    user_id: &str,
    channels: Vec<Channel>,
) -> Result<ResolvedSubscriptions> {
    resolve_with_url(client, token, client_id, user_id, channels, USERS_URL).await
}

async fn resolve_with_url(
    client: &Client,
    token: &str,
    client_id: &str,
    user_id: &str,
    channels: Vec<Channel>,
    users_url: &str,
) -> Result<ResolvedSubscriptions> {
    let mut ids = HashMap::new();
    for chunk in channels.chunks(100) {
        let mut pending = vec![chunk];
        while let Some(group) = pending.pop() {
            let query: Vec<(&str, &str)> = group
                .iter()
                .map(|channel| ("login", channel.username.as_str()))
                .collect();
            let response = client
                .get(users_url)
                .bearer_auth(token)
                .header("Client-Id", client_id)
                .query(&query)
                .send()
                .await
                .context(tr!(unable_to_look_up_twitch_usernames))?;
            let status = response.status();
            if status == reqwest::StatusCode::BAD_REQUEST && group.len() > 1 {
                let (left, right) = group.split_at(group.len() / 2);
                pending.push(right);
                pending.push(left);
                continue;
            }
            if !status.is_success() {
                let body = response.text().await?;
                if status == reqwest::StatusCode::BAD_REQUEST && group.len() == 1 {
                    console_err!(
                        "{}: {}",
                        tr!(channel, group[0].username),
                        tr!(twitch_username_lookup_http, status, body)
                    );
                    continue;
                }
                anyhow::bail!("{}", tr!(twitch_username_lookup_http, status, body));
            }
            let users: UsersResponse = response
                .json()
                .await
                .context(tr!(invalid_twitch_username_lookup_response))?;
            for user in users.data {
                ids.insert(user.login.to_ascii_lowercase(), user.id);
            }
        }
    }
    prepare(channels, &ids, user_id)
}

fn prepare(
    channels: Vec<Channel>,
    ids: &HashMap<String, String>,
    user_id: &str,
) -> Result<ResolvedSubscriptions> {
    let mut subscriptions = Vec::new();
    let mut missing_usernames = Vec::new();
    for channel in channels {
        let Some(broadcaster_id) = ids.get(&channel.username) else {
            missing_usernames.push(channel.username);
            continue;
        };
        let events = match channel.events {
            EventSelection::Single(name) => vec![Event::Named(name)],
            EventSelection::List(events) => events,
        };
        for excluded in &channel.exclude_events {
            anyhow::ensure!(
                EVENTS.iter().any(|entry| entry.name == excluded)
                    || events.iter().any(|event| matches!(event, Event::Custom(custom) if custom.event_type == *excluded)),
                "{}",
                tr!(unknown_excluded_event, excluded)
            );
        }
        let mut expanded = Vec::new();
        for event in events {
            match event {
                Event::Named(name)
                    if matches!(name.as_str(), "all" | "public" | "private" | "chat") =>
                {
                    for entry in EVENTS {
                        let include = match name.as_str() {
                            "all" => true,
                            "public" => entry.visibility != Visibility::Private,
                            "private" => entry.visibility == Visibility::Private,
                            "chat" => entry.visibility == Visibility::Chat,
                            _ => unreachable!(),
                        };
                        if include {
                            expanded.push(Event::Named(entry.name.to_owned()));
                        }
                    }
                }
                other => expanded.push(other),
            }
        }
        let first = subscriptions.len();
        for event in expanded {
            let (event_type, version, condition) = match event {
                Event::Named(name) => {
                    let (version, condition) = named_event(&name, broadcaster_id, user_id)
                        .with_context(|| tr!(channel, channel.username))?;
                    (name, version.to_string(), condition)
                }
                Event::Custom(custom) => {
                    anyhow::ensure!(
                        !custom.event_type.trim().is_empty() && !custom.version.trim().is_empty(),
                        "{}",
                        tr!(empty_type_or_version_for, channel.username)
                    );
                    anyhow::ensure!(
                        custom.condition.is_object(),
                        "{}",
                        tr!(condition_for_must_be_a_json_object, custom.event_type)
                    );
                    let mut condition = custom.condition;
                    replace_ids(&mut condition, broadcaster_id, user_id);
                    (custom.event_type, custom.version, condition)
                }
            };
            if channel.exclude_events.contains(&event_type) {
                continue;
            }
            if subscriptions[first..]
                .iter()
                .any(|existing: &Subscription| {
                    existing.event_type == event_type
                        && existing.version == version
                        && existing.condition == condition
                })
            {
                continue;
            }
            subscriptions.push(Subscription {
                username: channel.username.clone(),
                event_type,
                version,
                condition,
            });
        }
        anyhow::ensure!(
            subscriptions.len() > first,
            "{}",
            tr!(no_events_configured_for, channel.username)
        );
    }
    Ok(ResolvedSubscriptions {
        subscriptions,
        missing_usernames,
    })
}

fn named_event(name: &str, broadcaster_id: &str, user_id: &str) -> Result<(&'static str, Value)> {
    let entry = EVENTS
        .iter()
        .find(|entry| entry.name == name)
        .with_context(|| tr!(unknown_event_configuration, name))?;
    let condition = match entry.condition {
        Condition::Broadcaster => json!({"broadcaster_user_id": broadcaster_id}),
        Condition::IncomingRaid => json!({"to_broadcaster_user_id": broadcaster_id}),
        Condition::Chat => json!({"broadcaster_user_id": broadcaster_id, "user_id": user_id}),
        Condition::Moderator => {
            json!({"broadcaster_user_id": broadcaster_id, "moderator_user_id": user_id})
        }
    };
    Ok((entry.version, condition))
}

fn replace_ids(value: &mut Value, broadcaster_id: &str, user_id: &str) {
    match value {
        Value::String(text) if text == "$broadcaster_id" => *text = broadcaster_id.to_owned(),
        Value::String(text) if text == "$user_id" => *text = user_id.to_owned(),
        Value::Array(values) => {
            for value in values {
                replace_ids(value, broadcaster_id, user_id);
            }
        }
        Value::Object(values) => {
            for value in values.values_mut() {
                replace_ids(value, broadcaster_id, user_id);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
#[path = "../tests/unit/config.rs"]
mod tests;
