use std::collections::HashMap;
use std::io::Cursor;

use anyhow::{Context, Result};
use eframe::egui;
use serde::Deserialize;

pub(super) const BADGES_URL: &str = "https://api.twitch.tv/helix/chat/badges";
const MAX_IMAGE_BYTES: usize = 2_000_000;
const MAX_IMAGE_DIMENSION: u32 = 1024;
pub(super) const MAX_PROVIDER_JSON_BYTES: usize = 8 * 1024 * 1024;

pub(crate) type BadgeCatalog = HashMap<(String, String), Badge>;

#[derive(Clone)]
pub(crate) struct Badge {
    pub(super) url: String,
    pub(super) title: String,
}

#[derive(Deserialize)]
struct BadgeResponse {
    data: Vec<BadgeSet>,
}

#[derive(Deserialize)]
struct BadgeSet {
    set_id: String,
    versions: Vec<BadgeVersion>,
}

#[derive(Deserialize)]
struct BadgeVersion {
    id: String,
    image_url_2x: String,
    title: String,
}

pub(super) async fn load_image(client: &reqwest::Client, url: &str) -> Result<egui::ColorImage> {
    validate_image_url(url)?;
    let response = client.get(url).send().await?;
    anyhow::ensure!(
        !response.status().is_redirection(),
        "Image redirects are not allowed"
    );
    let mut response = response.error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        anyhow::ensure!(
            chunk.len() <= MAX_IMAGE_BYTES - bytes.len(),
            "Image exceeds 2 MB"
        );
        bytes.extend_from_slice(&chunk);
    }

    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIMENSION);
    limits.max_image_height = Some(MAX_IMAGE_DIMENSION);
    limits.max_alloc = Some(16_000_000);
    reader.limits(limits);
    let image = reader.decode()?.to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    anyhow::ensure!(
        size[0] <= MAX_IMAGE_DIMENSION as usize && size[1] <= MAX_IMAGE_DIMENSION as usize,
        "Image is too large"
    );
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        size,
        image.as_raw(),
    ))
}

pub(super) fn validate_image_url(value: &str) -> Result<()> {
    let url = reqwest::Url::parse(value).context(tr!(invalid_image_url))?;
    let is_provider = url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some("static-cdn.jtvnw.net" | "cdn.betterttv.net" | "cdn.7tv.app")
        );

    #[cfg(test)]
    let is_local_test = {
        use std::net::IpAddr;
        url.scheme() == "http"
            && url.port().is_some()
            && url
                .host_str()
                .and_then(|host| host.parse::<IpAddr>().ok())
                .is_some_and(|ip| ip.is_loopback())
    };
    #[cfg(not(test))]
    let is_local_test = false;

    anyhow::ensure!(is_provider || is_local_test, "{}", tr!(invalid_image_url));
    Ok(())
}

pub(super) async fn load_badges(
    client: &reqwest::Client,
    base_url: &str,
    client_id: &str,
    token: &str,
    channel: Option<&str>,
) -> Result<BadgeCatalog> {
    let url = if channel.is_some() {
        base_url.to_owned()
    } else {
        format!("{base_url}/global")
    };
    let mut request = client
        .get(url)
        .header("Client-Id", client_id)
        .bearer_auth(token);
    if let Some(channel) = channel {
        request = request.query(&[("broadcaster_id", channel)]);
    }
    let response = request.send().await?.error_for_status()?;
    let response: BadgeResponse = read_limited_json(response).await?;
    let mut catalog = HashMap::new();
    for set in response.data {
        for version in set.versions {
            let url = reqwest::Url::parse(&version.image_url_2x)?;
            anyhow::ensure!(
                url.scheme() == "https"
                    && url.host_str() == Some("static-cdn.jtvnw.net")
                    && url.port_or_known_default() == Some(443)
                    && url.username().is_empty()
                    && url.password().is_none(),
                "Invalid Twitch badge image URL"
            );
            catalog.insert(
                (set.set_id.clone(), version.id),
                Badge {
                    url: version.image_url_2x,
                    title: version.title,
                },
            );
        }
    }
    Ok(catalog)
}

#[derive(Deserialize)]
pub(super) struct BttvEmote {
    id: String,
    code: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BttvChannel {
    channel_emotes: Vec<BttvEmote>,
    shared_emotes: Vec<BttvEmote>,
}

#[derive(Deserialize)]
struct SevenTvEmote {
    id: String,
    name: String,
    data: Option<SevenTvData>,
}

#[derive(Deserialize)]
struct SevenTvData {
    animated: bool,
}

#[derive(Deserialize)]
pub(super) struct SevenTvSet {
    emotes: Vec<SevenTvEmote>,
}

#[derive(Deserialize)]
pub(super) struct SevenTvChannel {
    emote_set: Option<SevenTvSet>,
}

pub(super) fn insert_bttv(emotes: Vec<BttvEmote>, catalog: &mut HashMap<String, String>) {
    for emote in emotes {
        if valid_id(&emote.id) {
            catalog.insert(
                emote.code,
                format!("https://cdn.betterttv.net/emote/{}/1x.webp", emote.id),
            );
        }
    }
}

pub(super) fn insert_seventv(set: SevenTvSet, catalog: &mut HashMap<String, String>) {
    for emote in set.emotes {
        if valid_id(&emote.id)
            && let Some(data) = emote.data
        {
            let file = if data.animated {
                "1x_static.webp"
            } else {
                "1x.webp"
            };
            catalog.insert(
                emote.name,
                format!("https://cdn.7tv.app/emote/{}/{file}", emote.id),
            );
        }
    }
}

pub(super) async fn get_json<T: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
    allow_missing: bool,
) -> Result<Option<T>> {
    let response = client.get(url).send().await?;
    if allow_missing && response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let response = response.error_for_status()?;
    Ok(Some(read_limited_json(response).await?))
}

async fn read_limited_json<T: serde::de::DeserializeOwned>(
    mut response: reqwest::Response,
) -> Result<T> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        anyhow::ensure!(
            chunk.len() <= MAX_PROVIDER_JSON_BYTES - bytes.len(),
            "{}",
            tr!(provider_response_too_large)
        );
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).context(tr!(invalid_provider_json_response))
}

pub(super) async fn load_catalog(
    client: &reqwest::Client,
    channel: &str,
) -> (HashMap<String, String>, Vec<String>) {
    let mut catalog = HashMap::new();
    let mut errors = Vec::new();
    let global_bttv = get_json::<Vec<BttvEmote>>(
        client,
        "https://api.betterttv.net/3/cached/emotes/global",
        false,
    )
    .await;
    let global_7tv =
        get_json::<SevenTvSet>(client, "https://7tv.io/v3/emote-sets/global", false).await;
    let channel_bttv = get_json::<BttvChannel>(
        client,
        &format!("https://api.betterttv.net/3/cached/users/twitch/{channel}"),
        true,
    )
    .await;
    let channel_7tv = get_json::<SevenTvChannel>(
        client,
        &format!("https://7tv.io/v3/users/twitch/{channel}"),
        true,
    )
    .await;

    macro_rules! collect_result {
        ($result:expr, $provider:expr, $body:expr) => {
            match $result {
                Ok(Some(value)) => $body(value, &mut catalog),
                Ok(None) => {}
                Err(error) => errors.push(format!("{}: {error:#}", $provider)),
            }
        };
    }
    collect_result!(global_bttv, "BetterTTV", insert_bttv);
    collect_result!(global_7tv, "7TV", insert_seventv);
    collect_result!(channel_bttv, "BetterTTV", |channel: BttvChannel,
                                                catalog: &mut HashMap<
        String,
        String,
    >| {
        insert_bttv(channel.channel_emotes, catalog);
        insert_bttv(channel.shared_emotes, catalog);
    });
    collect_result!(channel_7tv, "7TV", |channel: SevenTvChannel, catalog| {
        if let Some(set) = channel.emote_set {
            insert_seventv(set, catalog);
        }
    });
    (catalog, errors)
}

pub(super) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}
