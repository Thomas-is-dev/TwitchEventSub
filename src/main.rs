#[macro_use]
mod i18n;
#[macro_use]
mod console;

mod auth;
mod config;
mod event_catalog;
mod events;
mod eventsub;
mod gui;
mod handlers;
mod streams;
mod subscriptions;

use std::future::Future;
use std::sync::mpsc::Receiver;

use anyhow::{Context, Result};

fn main() {
    if let Err(error) = start() {
        console_err!("{}: {error:#}", tr!(error));
        std::process::exit(1);
    }
}

fn start() -> Result<()> {
    let options = parse_args(std::env::args().skip(1))?;
    let runtime = tokio::runtime::Runtime::new()?;
    let Some(prepared) = runtime.block_on(prepare(options.check_auth))? else {
        return Ok(());
    };
    let missing = prepared.resolved.missing_usernames.clone();
    launch(
        &runtime,
        &missing,
        options.no_gui,
        |gui| run(prepared, gui),
        gui::open,
    )
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Options {
    check_auth: bool,
    no_gui: bool,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Options> {
    let mut options = Options::default();
    for arg in args {
        match arg.as_str() {
            "--check-auth" if !options.check_auth => options.check_auth = true,
            "--nogui" if !options.no_gui => options.no_gui = true,
            _ => anyhow::bail!(tr!(usage_cargo_run_check_auth)),
        }
    }
    Ok(options)
}

fn launch<W, F, O>(
    runtime: &tokio::runtime::Runtime,
    missing: &[String],
    no_gui: bool,
    worker: W,
    open_window: O,
) -> Result<()>
where
    W: FnOnce(Option<gui::GuiSender>) -> F + Send + 'static,
    F: Future<Output = Result<()>> + Send + 'static,
    O: FnOnce(Receiver<gui::GuiEvent>, gui::GuiSender, tokio::runtime::Handle) -> Result<()>,
{
    for username in missing {
        console_err!("{}", tr!(twitch_username_not_found, username));
    }
    if no_gui || !missing.is_empty() {
        if missing.is_empty() {
            console_out!("{}", tr!(gui_disabled));
        } else {
            console_err!("{}", tr!(gui_hidden_missing_usernames));
        }
        return runtime.block_on(worker(None));
    }

    let (sender, receiver) = std::sync::mpsc::sync_channel(1024);
    let worker_sender = sender.clone();
    runtime.spawn(async move {
        if let Err(error) = worker(Some(worker_sender.clone())).await {
            console_err!("{}: {error:#}", tr!(error));
            gui::send(&worker_sender, gui::GuiEvent::Error(format!("{error:#}")));
        }
    });
    open_window(receiver, sender, runtime.handle().clone())
}

struct Prepared {
    http: reqwest::Client,
    auth: auth::Auth,
    client_id: String,
    user_id: String,
    resolved: config::ResolvedSubscriptions,
    ignored_users: Vec<String>,
    show_keepalive: bool,
}

async fn prepare(check_auth: bool) -> Result<Option<Prepared>> {
    match dotenvy::dotenv() {
        Ok(_) => {}
        Err(dotenvy::Error::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(error).context(tr!(unable_to_load_env));
        }
    }

    let show_keepalive = if check_auth {
        false
    } else {
        parse_show_keepalive(std::env::var("TWITCH_SHOW_KEEPALIVE"))?
    };
    let token =
        std::env::var("TWITCH_ACCESS_TOKEN").context(tr!(twitch_access_token_missing_from_env))?;
    let client_id =
        std::env::var("TWITCH_CLIENT_ID").context(tr!(twitch_client_id_missing_from_env))?;
    let http = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(15))
        .build()?;
    let mut auth = auth::Auth::from_env(client_id.clone(), token)?;
    let (user_id, _) = auth.validate(&http).await?;
    if check_auth {
        console_out!("{}", tr!(auth_valid));
        return Ok(None);
    }

    let settings = config::load(std::path::Path::new("channels.json"))?;
    let resolved = config::resolve(
        &http,
        auth.access_token(),
        &client_id,
        &user_id,
        settings.channels,
    )
    .await?;
    Ok(Some(Prepared {
        http,
        auth,
        client_id,
        user_id,
        resolved,
        ignored_users: settings.ignored_users,
        show_keepalive,
    }))
}

async fn run(mut prepared: Prepared, gui: Option<gui::GuiSender>) -> Result<()> {
    if prepared.resolved.subscriptions.is_empty() {
        console_err!("{}", tr!(no_resolved_channels_waiting));
        return std::future::pending().await;
    }

    eventsub::eventsub_loop(
        &prepared.http,
        &mut prepared.auth,
        eventsub::EventSubConfig {
            client_id: &prepared.client_id,
            user_id: &prepared.user_id,
            wanted: &prepared.resolved.subscriptions,
            ignored_users: &prepared.ignored_users,
            show_keepalive: prepared.show_keepalive,
            eventsub_url: eventsub::EVENTSUB_URL,
            api_url: subscriptions::API_URL,
            streams_url: Some(streams::API_URL),
        },
        gui.as_ref(),
    )
    .await
}

fn parse_show_keepalive(value: std::result::Result<String, std::env::VarError>) -> Result<bool> {
    match value {
        Ok(value) if value == "true" => Ok(true),
        Ok(value) if value == "false" => Ok(false),
        Err(std::env::VarError::NotPresent) => Ok(false),
        Ok(_) => anyhow::bail!(tr!(twitch_show_keepalive_must_be_true_or_false)),
        Err(error) => Err(error).context(tr!(invalid_twitch_show_keepalive)),
    }
}

#[cfg(test)]
#[path = "../tests/unit/startup.rs"]
mod tests;
