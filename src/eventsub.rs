use crate::{auth, config, events, streams, subscriptions};
use anyhow::{Context, Result};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use std::future::Future;
use std::io::Write;
use std::pin::Pin;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::time::Instant;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite::Message};

pub(crate) const EVENTSUB_URL: &str = "wss://eventsub.wss.twitch.tv/ws";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const KEEPALIVE_GRACE: Duration = Duration::from_secs(3);
const MAX_RETRY: Duration = Duration::from_secs(60);

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;
type Connection = (Socket, Session);
type Migration = Pin<Box<dyn Future<Output = Result<Connection>> + Send>>;
type SubscriptionRequest = Pin<Box<dyn Future<Output = (usize, Result<()>)> + Send>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SubscriptionState {
    Pending(Instant),
    Active,
    Refused,
    Revoked,
}

fn mark_revoked(
    wanted: &[config::Subscription],
    states: &mut [SubscriptionState],
    revoked: &Value,
) {
    for (subscription, state) in wanted.iter().zip(states.iter_mut()) {
        if revoked["type"].as_str() == Some(subscription.event_type.as_str())
            && revoked["version"].as_str() == Some(subscription.version.as_str())
            && revoked["condition"] == subscription.condition
        {
            *state = SubscriptionState::Revoked;
        }
    }
}

struct Session {
    id: String,
    keepalive: Duration,
}

async fn connect_session(url: &str) -> Result<Connection> {
    tokio::time::timeout(CONNECT_TIMEOUT, async {
        let (mut socket, _) = connect_async(url).await?;
        loop {
            let message = socket
                .next()
                .await
                .context("WebSocket closed before welcome")??;
            match message {
                Message::Text(text) => {
                    let json: Value = serde_json::from_str(text.as_ref())?;
                    let session = parse_welcome(&json)?;
                    return Ok((socket, session));
                }
                Message::Ping(_) => socket
                    .flush()
                    .await
                    .context("Failed to respond to WebSocket ping before welcome")?,
                Message::Pong(_) => {}
                Message::Close(frame) => {
                    anyhow::bail!("WebSocket closed before welcome: {frame:?}")
                }
                _ => anyhow::bail!("Unexpected non-text WebSocket message before welcome"),
            }
        }
    })
    .await
    .context("WebSocket connection or welcome timed out")?
}

fn parse_welcome(json: &Value) -> Result<Session> {
    anyhow::ensure!(
        json["metadata"]["message_type"] == "session_welcome",
        "Expected a welcome message, received message type: {:?}",
        json["metadata"]["message_type"].as_str()
    );
    let session = &json["payload"]["session"];
    let id = session["id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .context(tr!(session_id_missing_from_welcome_message))?;
    let seconds = session["keepalive_timeout_seconds"]
        .as_u64()
        .filter(|seconds| (1..=600).contains(seconds))
        .context("Invalid keepalive timeout in welcome message")?;
    Ok(Session {
        id: id.to_owned(),
        keepalive: Duration::from_secs(seconds) + KEEPALIVE_GRACE,
    })
}

fn validate_reconnect_url(value: &str) -> Result<()> {
    let url = reqwest::Url::parse(value).context(tr!(invalid_eventsub_reconnect_url))?;
    let is_twitch = url.scheme() == "wss"
        && url.host_str() == Some("eventsub.wss.twitch.tv")
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none();

    #[cfg(test)]
    let is_local_test = {
        use std::net::IpAddr;
        url.scheme() == "ws"
            && url.port().is_some()
            && url
                .host_str()
                .and_then(|host| host.parse::<IpAddr>().ok())
                .is_some_and(|ip| ip.is_loopback())
    };
    #[cfg(not(test))]
    let is_local_test = false;

    anyhow::ensure!(
        is_twitch || is_local_test,
        "{}",
        tr!(invalid_eventsub_reconnect_url)
    );
    Ok(())
}

fn next_retry(delay: Duration) -> Duration {
    delay.saturating_mul(2).min(MAX_RETRY)
}

#[derive(Clone, Copy)]
pub(crate) struct EventSubConfig<'a> {
    pub(crate) client_id: &'a str,
    pub(crate) user_id: &'a str,
    pub(crate) wanted: &'a [config::Subscription],
    pub(crate) ignored_users: &'a [String],
    pub(crate) show_keepalive: bool,
    pub(crate) eventsub_url: &'a str,
    pub(crate) api_url: &'a str,
    pub(crate) streams_url: Option<&'a str>,
}

pub(crate) async fn eventsub_loop(
    http: &reqwest::Client,
    auth: &mut auth::Auth,
    config: EventSubConfig<'_>,
    gui: Option<&crate::gui::GuiSender>,
) -> Result<()> {
    let (token_sender, token_receiver) =
        tokio::sync::watch::channel(auth.access_token().to_owned());
    if let Some(gui) = gui {
        crate::gui::send(
            gui,
            crate::gui::GuiEvent::BadgeAuth(config.client_id.to_owned(), token_receiver.clone()),
        );
    }
    tokio::try_join!(
        validate_periodically(http, auth, config.user_id, token_sender),
        connection_loop(http, &config, token_receiver, gui)
    )?;
    Ok(())
}

async fn validate_periodically(
    http: &reqwest::Client,
    auth: &mut auth::Auth,
    user_id: &str,
    token_sender: tokio::sync::watch::Sender<String>,
) -> Result<()> {
    let mut delay = Duration::from_secs(3600);
    loop {
        tokio::time::sleep(delay).await;
        match auth.validate(http).await {
            Ok((validated_user_id, refreshed)) => {
                anyhow::ensure!(
                    validated_user_id == user_id,
                    "{}",
                    tr!(refreshed_account_mismatch)
                );
                delay = Duration::from_secs(3600);
                if refreshed {
                    console_out!("{}", tr!(reconnecting_after_refresh));
                    token_sender.send_replace(auth.access_token().to_owned());
                }
            }
            Err(error) if subscriptions::is_transient(&error) => {
                console_err!("{}: {error:#}", tr!(validation_retry));
                delay = Duration::from_secs(60);
            }
            Err(error) => return Err(error),
        }
    }
}

async fn connection_loop(
    http: &reqwest::Client,
    config: &EventSubConfig<'_>,
    mut tokens: tokio::sync::watch::Receiver<String>,
    gui: Option<&crate::gui::GuiSender>,
) -> Result<()> {
    let EventSubConfig {
        client_id,
        wanted,
        ignored_users,
        show_keepalive,
        eventsub_url,
        api_url,
        streams_url,
        ..
    } = *config;
    let mut retry = Duration::from_secs(1);
    loop {
        console_out!("{}", tr!(connecting_to_twitch_eventsub));
        let (mut socket, mut session) = match connect_session(eventsub_url).await {
            Ok(connection) => connection,
            Err(error) => {
                console_err!("{}: {error:#}", tr!(unable_to_connect_to_twitch_eventsub));
                console_err!("{}", tr!(retry_in_seconds, retry.as_secs()));
                tokio::time::sleep(retry).await;
                retry = next_retry(retry);
                continue;
            }
        };
        // console_out!("{}", tr!(connected_session, session.id));
        let token = tokens.borrow_and_update().clone();
        let connected_at = Instant::now();
        let mut deadline = Instant::now() + session.keepalive;
        let mut migration: Option<Migration> = None;
        let mut migration_url: Option<String> = None;
        let mut states = vec![SubscriptionState::Pending(Instant::now()); wanted.len()];
        let mut request: Option<SubscriptionRequest> = None;
        let mut initial_complete = false;
        let mut dirty = std::collections::HashSet::new();
        let mut snapshot = None;
        loop {
            if request.is_none() && migration.is_none() {
                if let Some(url) = migration_url.take() {
                    migration = Some(Box::pin(async move { connect_session(&url).await }));
                } else if let Some((index, _)) = states.iter().enumerate().find(|(_, state)| {
                    matches!(state, SubscriptionState::Pending(at) if *at <= Instant::now())
                }) {
                    let http = http.clone();
                    let api_url = api_url.to_owned();
                    let token = token.clone();
                    let session_id = session.id.clone();
                    let client_id = client_id.to_owned();
                    let subscription = wanted[index].clone();
                    request = Some(Box::pin(async move {
                        let result = subscriptions::subscribe(&http, &api_url, &token, &session_id, &client_id, &subscription).await;
                        (index, result)
                    }));
                }
            }
            if !initial_complete && request.is_none()
                && !states.iter().any(|state| matches!(state, SubscriptionState::Pending(at) if *at <= Instant::now()))
            {
                initial_complete = true;
                snapshot = streams_url.map(|url| Box::pin(streams::initial_states(http, url, &token, client_id, wanted)));
            }
            if request.is_none()
                && !states.iter().any(|state| {
                    matches!(
                        state,
                        SubscriptionState::Active | SubscriptionState::Pending(_)
                    )
                })
            {
                anyhow::bail!("{}", tr!(no_eventsub_subscriptions_could_be_created));
            }
            let retry_at = states
                .iter()
                .filter_map(|state| match state {
                    SubscriptionState::Pending(at) if *at > Instant::now() => Some(*at),
                    _ => None,
                })
                .min();
            tokio::select! {
                result = async { request.as_mut().expect("request exists").await }, if request.is_some() => {
                    request = None;
                    let (index, result) = result;
                    if states[index] == SubscriptionState::Revoked {
                        continue;
                    }
                    match result {
                        Ok(()) => states[index] = SubscriptionState::Active,
                        Err(error) if subscriptions::is_transient(&error) => {
                            console_err!("{} {error:#}", tr!(subscribe_error));
                            console_err!("{}", tr!(subscription_retry, wanted[index].username, wanted[index].event_type));
                            states[index] = SubscriptionState::Pending(Instant::now() + Duration::from_secs(30));
                        }
                        Err(error) => {
                            console_err!("{} {error:#}", tr!(subscribe_error));
                            states[index] = SubscriptionState::Refused;
                        }
                    }
                }
                _ = async { tokio::time::sleep_until(retry_at.expect("retry exists")).await }, if retry_at.is_some() && request.is_none() => {}
                result = async { snapshot.as_mut().expect("snapshot exists").await }, if snapshot.is_some() => {
                    snapshot = None;
                    match result {
                        Ok(states) => for (name, online) in states {
                            if !dirty.contains(&name) {
                                console_out!("{}", tr!(stream_initial_state, name, if online { tr!(stream_online) } else { tr!(stream_offline) }));
                            }
                        },
                        Err(error) => console_err!("{}: {error:#}", tr!(streams_lookup_failed)),
                    }
                }
                result = async { migration.as_mut().expect("migration exists").await }, if migration.is_some() => {
                    migration = None;
                    match result {
                        Ok((new_socket, new_session)) => {
                            socket = new_socket;
                            session = new_session;
                            deadline = Instant::now() + session.keepalive;
                            console_out!("{}", tr!(migration_completed, session.id));
                        }
                        Err(_) => {
                            console_err!("{}", tr!(migration_failed));
                            break;
                        }
                    }
                }
                _ = tokio::time::sleep_until(deadline) => {
                    console_err!("{}", tr!(keepalive_timeout));
                    break;
                }
                changed = tokens.changed() => {
                    changed.context("Token validation stopped")?;
                    break;
                }
                message = socket.next() => match message {
                Some(Ok(message)) => match message {
                Message::Text(text) => {
                    let json: Value = serde_json::from_str(text.as_ref())?;
                    let message_type = json["metadata"]["message_type"].as_str().unwrap_or("");

                    match message_type {
                        "notification" => {
                            deadline = Instant::now() + session.keepalive;
                            let (event_type, event) = notification(&json)?;
                            if matches!(event_type, "stream.online" | "stream.offline") {
                                if let Some(login) = event["broadcaster_user_login"].as_str() {
                                    dirty.insert(login.to_ascii_lowercase());
                                } else {
                                    // An unidentified change makes every outstanding snapshot stale.
                                    snapshot = None;
                                    console_err!("{}", tr!(stream_snapshot_stale));
                                }
                            }
                            events::dispatch(event_type, event, gui, ignored_users);
                        }
                        "session_keepalive" => {
                            deadline = Instant::now() + session.keepalive;
                            write_keepalive(show_keepalive, &mut std::io::stdout().lock())?;
                        }
                        "session_reconnect" => {
                            if migration.is_none() && migration_url.is_none() {
                                if let Some(url) = json["payload"]["session"]["reconnect_url"].as_str().filter(|url| !url.is_empty()) {
                                    if let Err(error) = validate_reconnect_url(url) {
                                        console_err!("{}: {error:#}", tr!(invalid_eventsub_reconnect_url));
                                        break;
                                    }
                                    console_out!("{}", tr!(migration_started));
                                    migration_url = Some(url.to_owned());
                                } else {
                                    console_err!("{}", tr!(migration_url_missing));
                                    break;
                                }
                            }
                        }
                        "revocation" => {
                            console_err!("{}", tr!(subscription_revoked, json));
                            mark_revoked(wanted, &mut states, &json["payload"]["subscription"]);
                        }
                        other => console_out!("{}", tr!(eventsub_message, other, json)),
                    }
                }
                Message::Ping(_) => {
                    if let Err(error) = socket.flush().await {
                        console_err!("{}: {error}", tr!(websocket_error));
                        break;
                    }
                }
                Message::Close(frame) => {
                    console_out!("{}", tr!(connection_closed, frame));
                    break;
                }
                _ => {}
                },
                Some(Err(error)) => {
                    console_err!("{}: {error}", tr!(websocket_error));
                    break;
                }
                None => {
                    console_err!("{}", tr!(connection_ended));
                    break;
                }
                },
            }
        }
        if connected_at.elapsed() >= MAX_RETRY {
            retry = Duration::from_secs(1);
        }
        console_err!("{}", tr!(retry_in_seconds, retry.as_secs()));
        tokio::time::sleep(retry).await;
        retry = next_retry(retry);
    }
}

fn write_keepalive(show: bool, output: &mut impl Write) -> std::io::Result<()> {
    if show {
        writeln!(output, "EventSub : keepalive")?;
    }
    Ok(())
}

fn notification(json: &Value) -> Result<(&str, &Value)> {
    let event_type = json["metadata"]["subscription_type"]
        .as_str()
        .context(tr!(eventsub_notification_type_missing))?;
    let event = json["payload"]
        .get("event")
        .context(tr!(eventsub_notification_data_missing))?;
    Ok((event_type, event))
}

#[cfg(test)]
#[path = "../tests/unit/eventsub.rs"]
mod tests;
