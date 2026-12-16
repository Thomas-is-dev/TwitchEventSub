use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, TrySendError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use eframe::egui;
use serde_json::Value;
use tokio::runtime::Handle;
use tokio::sync::Semaphore;

mod assets;
#[cfg(test)]
use assets::{Badge, BttvEmote, SevenTvChannel, SevenTvSet, get_json, insert_bttv, insert_seventv};
use assets::{BadgeCatalog, load_badges, load_catalog, valid_id};

pub type GuiSender = SyncSender<GuiEvent>;
const MAX_MESSAGES: usize = 500;
const MAX_IMAGES: usize = 512;
const DEFAULT_FONT_SIZE: f32 = 20.0;
const DEFAULT_EMOTE_SIZE: f32 = 24.0;
const MESSAGE_COLOR: egui::Color32 = egui::Color32::from_gray(205);

pub enum GuiEvent {
    Chat(Value),
    Error(String),
    Catalog(String, HashMap<String, String>, Vec<String>),
    BadgeAuth(String, tokio::sync::watch::Receiver<String>),
    Badges(Option<String>, Result<BadgeCatalog, String>),
    Image(String, Result<egui::ColorImage, String>),
}

pub fn send(sender: &GuiSender, event: GuiEvent) {
    match sender.try_send(event) {
        Ok(()) | Err(TrySendError::Disconnected(_)) => {}
        Err(TrySendError::Full(_)) => console_err!("{}", tr!(gui_queue_full)),
    }
}

pub fn open(receiver: Receiver<GuiEvent>, sender: GuiSender, runtime: Handle) -> Result<()> {
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(15))
        .build()?;
    let image_client = build_image_client()?;
    let app = ChatApp {
        receiver,
        sender,
        runtime,
        client,
        image_client,
        messages: VecDeque::new(),
        catalogs: HashMap::new(),
        requested_channels: HashSet::new(),
        badge_auth: None,
        badge_catalogs: HashMap::new(),
        badge_retry: HashMap::new(),
        images: HashMap::new(),
        image_slots: Arc::new(Semaphore::new(8)),
        image_limit_reported: false,
        font_size: DEFAULT_FONT_SIZE,
        show_time: true,
        status: None,
    };
    eframe::run_native(
        tr!(gui_title),
        eframe::NativeOptions::default(),
        Box::new(move |context| {
            context.egui_ctx.set_visuals(egui::Visuals::dark());
            Ok(Box::new(app))
        }),
    )
    .map_err(|error| anyhow::anyhow!("{}: {error}", tr!(gui_window_error)))
}

fn build_image_client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()?)
}

enum ImageState {
    Loading,
    Ready(egui::TextureHandle),
    Failed,
}

#[derive(Clone)]
struct ChatMessage {
    event: Value,
    received_at: chrono::DateTime<chrono::Local>,
}

struct ChatApp {
    receiver: Receiver<GuiEvent>,
    sender: GuiSender,
    runtime: Handle,
    client: reqwest::Client,
    image_client: reqwest::Client,
    messages: VecDeque<ChatMessage>,
    catalogs: HashMap<String, HashMap<String, String>>,
    requested_channels: HashSet<String>,
    badge_auth: Option<(String, tokio::sync::watch::Receiver<String>)>,
    badge_catalogs: HashMap<Option<String>, BadgeCatalog>,
    badge_retry: HashMap<Option<String>, Instant>,
    images: HashMap<String, ImageState>,
    image_slots: Arc<Semaphore>,
    image_limit_reported: bool,
    font_size: f32,
    show_time: bool,
    status: Option<String>,
}

impl ChatApp {
    fn receive_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.receiver.try_recv() {
            match event {
                GuiEvent::Chat(event) => {
                    if let Some(channel) = event["broadcaster_user_id"].as_str() {
                        self.request_catalog(channel);
                        self.request_badges(None);
                        self.request_badges(Some(channel));
                    } else {
                        console_err!("{}", tr!(gui_missing_channel_id));
                    }
                    self.messages.push_back(ChatMessage {
                        event,
                        received_at: chrono::Local::now(),
                    });
                    if self.messages.len() > MAX_MESSAGES {
                        self.messages.pop_front();
                    }
                }
                GuiEvent::Error(error) => self.status = Some(error),
                GuiEvent::Catalog(channel, catalog, errors) => {
                    self.catalogs.insert(channel, catalog);
                    for error in errors {
                        console_err!("{}: {error}", tr!(gui_emote_error));
                        self.status = Some(format!("{}: {error}", tr!(gui_emote_error)));
                    }
                }
                GuiEvent::BadgeAuth(client_id, tokens) => {
                    self.badge_auth = Some((client_id, tokens));
                }
                GuiEvent::Badges(channel, result) => match result {
                    Ok(catalog) => {
                        self.badge_retry.insert(
                            channel.clone(),
                            Instant::now() + Duration::from_secs(30 * 60),
                        );
                        self.badge_catalogs.insert(channel, catalog);
                    }
                    Err(error) => {
                        console_err!("{}: {error}", tr!(gui_badge_error));
                        self.status = Some(format!("{}: {error}", tr!(gui_badge_error)));
                    }
                },
                GuiEvent::Image(url, Ok(image)) => {
                    let texture = ctx.load_texture(&url, image, egui::TextureOptions::LINEAR);
                    self.images.insert(url, ImageState::Ready(texture));
                }
                GuiEvent::Image(url, Err(error)) => {
                    console_err!("{}: {url}: {error}", tr!(gui_emote_error));
                    self.status = Some(format!("{}: {error}", tr!(gui_emote_error)));
                    self.images.insert(url, ImageState::Failed);
                }
            }
        }
    }

    fn request_badges(&mut self, channel: Option<&str>) {
        let Some((client_id, tokens)) = &self.badge_auth else {
            return;
        };
        let key = channel.map(str::to_owned);
        if self
            .badge_retry
            .get(&key)
            .is_some_and(|retry| *retry > Instant::now())
        {
            return;
        }
        self.badge_retry
            .insert(key.clone(), Instant::now() + Duration::from_secs(60));
        let client_id = client_id.clone();
        let token = tokens.borrow().clone();
        let client = self.client.clone();
        let sender = self.sender.clone();
        self.runtime.spawn(async move {
            let result = load_badges(
                &client,
                assets::BADGES_URL,
                &client_id,
                &token,
                key.as_deref(),
            )
            .await
            .map_err(|error| format!("{error:#}"));
            send(&sender, GuiEvent::Badges(key, result));
        });
    }

    fn request_catalog(&mut self, channel: &str) {
        if !valid_id(channel) || !self.requested_channels.insert(channel.to_owned()) {
            return;
        }
        let channel = channel.to_owned();
        let client = self.client.clone();
        let sender = self.sender.clone();
        self.runtime.spawn(async move {
            let (catalog, errors) = load_catalog(&client, &channel).await;
            send(&sender, GuiEvent::Catalog(channel, catalog, errors));
        });
    }

    fn request_image(&mut self, url: &str) {
        if self.images.contains_key(url) {
            return;
        }
        if self.images.len() >= MAX_IMAGES {
            if !self.image_limit_reported {
                self.status = Some(tr!(gui_image_limit).to_owned());
                console_err!("{}", tr!(gui_image_limit));
                self.image_limit_reported = true;
            }
            return;
        }
        self.images.insert(url.to_owned(), ImageState::Loading);
        let url = url.to_owned();
        let client = self.image_client.clone();
        let sender = self.sender.clone();
        let slots = self.image_slots.clone();
        self.runtime.spawn(async move {
            let result = async {
                let _permit = slots.acquire().await.context("Image worker stopped")?;
                assets::load_image(&client, &url).await
            }
            .await
            .map_err(|error| format!("{error:#}"));
            send(&sender, GuiEvent::Image(url, result));
        });
    }

    fn show_emote(&mut self, ui: &mut egui::Ui, name: &str, url: &str) {
        self.request_image(url);
        if let Some(ImageState::Ready(texture)) = self.images.get(url) {
            let original = texture.size_vec2();
            let size = DEFAULT_EMOTE_SIZE * self.font_size / DEFAULT_FONT_SIZE;
            let scale = (size / original.y).min(size / original.x);
            ui.add(egui::Image::new(texture).fit_to_exact_size(original * scale))
                .on_hover_text(name);
        } else {
            ui.label(name);
        }
    }

    fn show_text(&mut self, ui: &mut egui::Ui, channel: &str, text: &str) {
        for word in words_and_whitespace(text) {
            let url = self
                .catalogs
                .get(channel)
                .and_then(|catalog| catalog.get(word))
                .cloned();
            if let Some(url) = url {
                self.show_emote(ui, word, &url);
            } else {
                ui.label(word);
            }
        }
    }

    fn show_message(&mut self, ui: &mut egui::Ui, message: &ChatMessage) {
        let event = &message.event;
        let channel = event["broadcaster_user_id"].as_str().unwrap_or("");
        let name = event["broadcaster_user_name"].as_str().unwrap_or("?");
        let user = event["chatter_user_name"].as_str().unwrap_or("?");
        ui.scope(|ui| {
            ui.style_mut().override_font_id = Some(egui::FontId::proportional(self.font_size));
            ui.visuals_mut().override_text_color = Some(MESSAGE_COLOR);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if self.show_time {
                    ui.label(format!("[{}] ", message.received_at.format("%H:%M:%S")));
                }
                ui.label(
                    egui::RichText::new(format!("[{name}] "))
                        .strong()
                        .color(MESSAGE_COLOR),
                );
                if let Some(badges) = event["badges"].as_array() {
                    for badge in badges {
                        let (Some(set), Some(id)) =
                            (badge["set_id"].as_str(), badge["id"].as_str())
                        else {
                            continue;
                        };
                        let key = (set.to_owned(), id.to_owned());
                        let badge = self
                            .badge_catalogs
                            .get(&Some(channel.to_owned()))
                            .and_then(|catalog| catalog.get(&key))
                            .or_else(|| {
                                self.badge_catalogs
                                    .get(&None)
                                    .and_then(|catalog| catalog.get(&key))
                            })
                            .cloned();
                        if let Some(badge) = badge {
                            self.request_image(&badge.url);
                            if let Some(ImageState::Ready(texture)) = self.images.get(&badge.url) {
                                let size = 18.0 * self.font_size / DEFAULT_FONT_SIZE;
                                ui.add(
                                    egui::Image::new(texture)
                                        .fit_to_exact_size(egui::vec2(size, size)),
                                )
                                .on_hover_text(&badge.title);
                                ui.label(" ");
                                continue;
                            }
                        }
                        ui.label(format!("[{set}] "));
                    }
                }
                let color = event["color"]
                    .as_str()
                    .and_then(parse_user_color)
                    .unwrap_or_else(|| ui.visuals().text_color());
                ui.label(egui::RichText::new(user).strong().color(color));
                ui.strong(": ");
                if let Some(fragments) = event["message"]["fragments"]
                    .as_array()
                    .filter(|items| !items.is_empty())
                {
                    for fragment in fragments {
                        let text = fragment["text"].as_str().unwrap_or("");
                        let id = fragment["emote"]["id"].as_str();
                        if fragment["type"] == "emote" && id.is_some_and(valid_id) {
                            let url = format!(
                                "https://static-cdn.jtvnw.net/emoticons/v2/{}/default/dark/1.0",
                                id.unwrap()
                            );
                            self.show_emote(ui, text, &url);
                        } else {
                            self.show_text(ui, channel, text);
                        }
                    }
                } else if let Some(text) = event["message"]["text"].as_str() {
                    self.show_text(ui, channel, text);
                }
            });
        });
    }
}

impl eframe::App for ChatApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive_events(ctx);

        let scroll_to_bottom = egui::TopBottomPanel::bottom("chat_settings")
            .show(ctx, |ui| {
                chat_settings_bar(ui, &mut self.font_size, &mut self.show_time)
            })
            .inner;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading(tr!(gui_title));
            if let Some(status) = &self.status {
                ui.colored_label(egui::Color32::LIGHT_RED, status);
            }
            if self.messages.is_empty() {
                ui.label(tr!(gui_waiting));
            }
            chat_scroll_area(ui, scroll_to_bottom, |ui| {
                let messages: Vec<_> = self.messages.iter().cloned().collect();
                for message in &messages {
                    self.show_message(ui, message);
                }
            });
        });
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}

fn chat_settings_bar(ui: &mut egui::Ui, font_size: &mut f32, show_time: &mut bool) -> bool {
    ui.horizontal(|ui| {
        chat_settings_controls(ui, font_size, show_time);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let response = ui
                .add(egui::Button::new("").min_size(egui::vec2(36.0, 30.0)))
                .on_hover_text(tr!(gui_scroll_bottom));
            response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    ui.is_enabled(),
                    tr!(gui_scroll_bottom),
                )
            });
            let center = response.rect.center();
            let stroke = egui::Stroke::new(2.0_f32, ui.style().interact(&response).fg_stroke.color);
            let tip = center + egui::vec2(0.0, 6.0);
            ui.painter()
                .line_segment([center - egui::vec2(0.0, 6.0), tip], stroke);
            ui.painter()
                .line_segment([tip - egui::vec2(5.0, 5.0), tip], stroke);
            ui.painter()
                .line_segment([tip - egui::vec2(-5.0, 5.0), tip], stroke);
            response.clicked()
        })
        .inner
    })
    .inner
}

fn chat_scroll_area(
    ui: &mut egui::Ui,
    scroll_to_bottom: bool,
    content: impl FnOnce(&mut egui::Ui),
) -> egui::scroll_area::ScrollAreaOutput<()> {
    egui::ScrollArea::vertical()
        .stick_to_bottom(true)
        .animated(false)
        .show(ui, |ui| {
            content(ui);
            if scroll_to_bottom {
                ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
            }
        })
}

fn chat_settings_controls(ui: &mut egui::Ui, font_size: &mut f32, show_time: &mut bool) {
    ui.horizontal(|ui| {
        font_size_controls(ui, font_size);
        ui.checkbox(show_time, tr!(gui_show_time));
    });
}

fn font_size_controls(ui: &mut egui::Ui, font_size: &mut f32) {
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                *font_size > 10.0,
                egui::Button::new(egui::RichText::new("-").size(22.0))
                    .min_size(egui::vec2(36.0, 30.0)),
            )
            .clicked()
        {
            *font_size = (*font_size - 1.0).max(10.0);
        }
        if ui
            .add_enabled(
                *font_size < 32.0,
                egui::Button::new(egui::RichText::new("+").size(22.0))
                    .min_size(egui::vec2(36.0, 30.0)),
            )
            .clicked()
        {
            *font_size = (*font_size + 1.0).min(32.0);
        }
        ui.add(
            egui::DragValue::new(font_size)
                .range(10.0..=32.0)
                .speed(1.0)
                .fixed_decimals(0)
                .suffix(" px"),
        );
    });
}

fn parse_user_color(value: &str) -> Option<egui::Color32> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let rgb = u32::from_str_radix(hex, 16).ok()?;
    Some(egui::Color32::from_rgb(
        (rgb >> 16) as u8,
        (rgb >> 8) as u8,
        rgb as u8,
    ))
}

fn words_and_whitespace(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    for (index, ch) in text.char_indices() {
        if ch.is_whitespace() {
            if start < index {
                parts.push(&text[start..index]);
            }
            let end = index + ch.len_utf8();
            parts.push(&text[index..end]);
            start = end;
        }
    }
    if start < text.len() {
        parts.push(&text[start..]);
    }
    parts
}

#[cfg(test)]
#[path = "../tests/unit/gui.rs"]
mod tests;
