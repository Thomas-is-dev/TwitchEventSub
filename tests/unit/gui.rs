use super::*;

#[test]
fn splits_text_without_losing_whitespace_or_unicode() {
    let text = "émoji  catJAM\nKappa!";
    assert_eq!(
        words_and_whitespace(text),
        ["émoji", " ", " ", "catJAM", "\n", "Kappa!"]
    );
    assert_eq!(words_and_whitespace(text).concat(), text);
}

#[test]
fn accepts_only_safe_emote_ids() {
    assert!(valid_id("emotesv2_123-abc"));
    assert!(!valid_id("../abc"));
    assert!(!valid_id(""));
}

#[test]
fn image_urls_are_limited_to_https_provider_hosts() {
    for url in [
        "https://static-cdn.jtvnw.net/emotes/example",
        "https://cdn.betterttv.net/emote/example/1x.webp",
        "https://cdn.7tv.app/emote/example/1x.webp",
    ] {
        assert!(super::assets::validate_image_url(url).is_ok(), "{url}");
    }
    for url in [
        "http://cdn.7tv.app/emote/example/1x.webp",
        "https://127.0.0.1/image.png",
        "https://cdn.7tv.app.evil.example/emote/example/1x.webp",
        "https://user@cdn.7tv.app/emote/example/1x.webp",
        "https://cdn.7tv.app:8443/emote/example/1x.webp",
    ] {
        assert!(
            super::assets::validate_image_url(url).is_err(),
            "accepted {url}"
        );
    }
}

#[tokio::test]
async fn image_loader_does_not_follow_redirects() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let target = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target_address = target.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = [0; 1024];
        assert!(socket.read(&mut request).await.unwrap() > 0);
        socket
            .write_all(
                format!(
                    "HTTP/1.1 302 Found\r\nLocation: http://{target_address}/private\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .as_bytes(),
            )
            .await
            .unwrap();
    });
    let error = assets::load_image(
        &build_image_client().unwrap(),
        &format!("http://{address}/image"),
    )
    .await
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Image redirects are not allowed")
    );
    server.await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(100), target.accept())
            .await
            .is_err()
    );
}

#[test]
fn parses_twitch_colors_and_rejects_missing_or_invalid_values() {
    assert_eq!(
        parse_user_color("#ff009A"),
        Some(egui::Color32::from_rgb(255, 0, 154))
    );
    for color in ["", "#123", "FF0000", "#GG0000", "#ééé", "#12345678"] {
        assert_eq!(parse_user_color(color), None);
    }
}

#[test]
fn font_size_buttons_and_editable_value_work() {
    fn frame(
        ctx: &egui::Context,
        size: &mut f32,
        show_time: &mut bool,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .show(ctx, |ui| chat_settings_controls(ui, size, show_time));
            },
        )
    }

    fn click(ctx: &egui::Context, size: &mut f32, show_time: &mut bool, label: &str) {
        let output = frame(ctx, size, show_time, vec![]);
        let text = output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.job.text == label => Some(text),
                _ => None,
            })
            .expect("control label should be rendered");
        let pos = text.pos + text.galley.size() / 2.0;
        let pointer = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            ctx,
            size,
            show_time,
            vec![egui::Event::PointerMoved(pos), pointer(true)],
        );
        frame(ctx, size, show_time, vec![pointer(false)]);
    }

    let ctx = egui::Context::default();
    let mut size = DEFAULT_FONT_SIZE;
    let mut show_time = true;
    let output = frame(&ctx, &mut size, &mut show_time, vec![]);
    let position = |label: &str| {
        output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.job.text == label => {
                    Some(text.pos + text.galley.size() / 2.0)
                }
                _ => None,
            })
            .unwrap()
    };
    let minus = position("-");
    let plus = position("+");
    let value = position("20 px");
    assert!(minus.x < plus.x && plus.x < value.x);
    for label in ["-", "+"] {
        let text = output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.job.text == label => Some(text),
                _ => None,
            })
            .unwrap();
        assert_eq!(text.galley.job.sections[0].format.font_id.size, 22.0);
    }
    for pos in [minus, plus] {
        assert!(output.shapes.iter().any(|clipped| match &clipped.shape {
            egui::Shape::Rect(rect) => {
                rect.rect.contains(pos)
                    && (rect.rect.width() - 36.0).abs() < 0.1
                    && (rect.rect.height() - 30.0).abs() < 0.1
            }
            _ => false,
        }));
    }
    click(&ctx, &mut size, &mut show_time, "+");
    assert_eq!(size, 21.0);
    click(&ctx, &mut size, &mut show_time, "-");
    assert_eq!(size, 20.0);
    click(&ctx, &mut size, &mut show_time, "20 px");
    frame(
        &ctx,
        &mut size,
        &mut show_time,
        vec![egui::Event::Text("23".into())],
    );
    assert_eq!(size, 23.0);
    click(&ctx, &mut size, &mut show_time, tr!(gui_show_time));
    assert!(!show_time);
    click(&ctx, &mut size, &mut show_time, tr!(gui_show_time));
    assert!(show_time);
    let mut upper = 32.0;
    click(&egui::Context::default(), &mut upper, &mut show_time, "+");
    assert_eq!(upper, 32.0);
    let mut lower = 10.0;
    click(&egui::Context::default(), &mut lower, &mut show_time, "-");
    assert_eq!(lower, 10.0);
}

#[test]
fn arrow_returns_to_bottom_and_resumes_following_new_messages() {
    fn frame(
        ctx: &egui::Context,
        count: usize,
        events: Vec<egui::Event>,
    ) -> (
        egui::FullOutput,
        egui::scroll_area::ScrollAreaOutput<()>,
        bool,
    ) {
        let mut scroll = None;
        let mut clicked = false;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640.0, 300.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                clicked = egui::TopBottomPanel::bottom("chat_settings")
                    .show(ctx, |ui| chat_settings_bar(ui, &mut 20.0, &mut true))
                    .inner;
                egui::CentralPanel::default().show(ctx, |ui| {
                    scroll = Some(chat_scroll_area(ui, clicked, |ui| {
                        for index in 0..count {
                            ui.label(format!("Message {index}"));
                        }
                    }));
                });
            },
        );
        (output, scroll.unwrap(), clicked)
    }

    fn at_bottom(scroll: &egui::scroll_area::ScrollAreaOutput<()>) -> bool {
        (scroll.state.offset.y - (scroll.content_size.y - scroll.inner_rect.height()).max(0.0))
            .abs()
            < 1.0
    }

    let ctx = egui::Context::default();
    frame(&ctx, 100, vec![]);
    let (_, bottom, _) = frame(&ctx, 100, vec![]);
    assert!(at_bottom(&bottom));
    frame(
        &ctx,
        100,
        vec![egui::Event::PointerMoved(egui::pos2(30.0, 100.0))],
    );
    let (_, scrolled, _) = frame(
        &ctx,
        100,
        vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 7.0),
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(!at_bottom(&scrolled));
    let (output, paused, _) = frame(&ctx, 101, vec![]);
    assert!(!at_bottom(&paused));
    let arrow = output
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::LineSegment { points, .. }
                if points[0].x == points[1].x
                    && (points[1].y - points[0].y - 12.0).abs() < 0.1
                    && points[0].x > 500.0
                    && points[0].y > 250.0 =>
            {
                Some(points[0] + (points[1] - points[0]) / 2.0)
            }
            _ => None,
        })
        .expect("arrow must be visible");
    let pointer = |pressed| egui::Event::PointerButton {
        pos: arrow,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&ctx, 101, vec![egui::Event::PointerMoved(arrow)]);
    frame(&ctx, 101, vec![pointer(true)]);
    let (_, jumped, clicked) = frame(&ctx, 101, vec![pointer(false)]);
    assert!(clicked, "button did not receive click");
    assert!(at_bottom(&jumped));
    let (_, following, _) = frame(&ctx, 102, vec![]);
    assert!(at_bottom(&following));
}

#[test]
fn maps_provider_emotes_and_prefers_channel_entries() {
    let bttv: Vec<BttvEmote> = serde_json::from_value(serde_json::json!([
        {"id": "123", "code": "Hello"},
        {"id": "../bad", "code": "Unsafe"}
    ]))
    .unwrap();
    let seven: SevenTvSet = serde_json::from_value(serde_json::json!({"emotes": [
        {"id": "abc", "name": "Hello", "data": {"animated": true}},
        {"id": "def", "name": "Still", "data": {"animated": false}},
        {"id": "gone", "name": "Gone", "data": null}
    ]}))
    .unwrap();
    let mut catalog = HashMap::new();
    insert_bttv(bttv, &mut catalog);
    assert_eq!(
        catalog["Hello"],
        "https://cdn.betterttv.net/emote/123/1x.webp"
    );
    insert_seventv(seven, &mut catalog);
    assert_eq!(
        catalog["Hello"],
        "https://cdn.7tv.app/emote/abc/1x_static.webp"
    );
    assert_eq!(catalog["Still"], "https://cdn.7tv.app/emote/def/1x.webp");
    assert!(!catalog.contains_key("Unsafe"));
    assert!(!catalog.contains_key("Gone"));
}

#[test]
fn renders_twitch_bttv_and_7tv_emote_textures() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (sender, receiver) = std::sync::mpsc::sync_channel(4);
    let ctx = egui::Context::default();
    let twitch_url = "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0";
    let bttv_url = "https://cdn.betterttv.net/emote/123/1x.webp";
    let seventv_url = "https://cdn.7tv.app/emote/456/1x.webp";
    let image = egui::ColorImage::from_rgba_unmultiplied([2, 2], &[255; 16]);
    let twitch = ctx.load_texture(twitch_url, image.clone(), egui::TextureOptions::LINEAR);
    let wide_image = egui::ColorImage::from_rgba_unmultiplied([4, 2], &[255; 32]);
    let bttv = ctx.load_texture(bttv_url, wide_image, egui::TextureOptions::LINEAR);
    let image = egui::ColorImage::from_rgba_unmultiplied([2, 2], &[128; 16]);
    let seventv = ctx.load_texture(seventv_url, image, egui::TextureOptions::LINEAR);
    let texture_ids = [twitch.id(), bttv.id(), seventv.id()];
    let badge_url = "https://static-cdn.jtvnw.net/badges/v1/channel/2";
    let global_badge_url = "https://static-cdn.jtvnw.net/badges/v1/global/2";
    let badge_image = egui::ColorImage::from_rgba_unmultiplied([2, 2], &[255; 16]);
    let badge = ctx.load_texture(badge_url, badge_image.clone(), egui::TextureOptions::LINEAR);
    let global_badge =
        ctx.load_texture(global_badge_url, badge_image, egui::TextureOptions::LINEAR);
    let badge_id = badge.id();
    let global_badge_id = global_badge.id();
    let mut app = ChatApp {
        receiver,
        sender,
        runtime: runtime.handle().clone(),
        client: reqwest::Client::new(),
        image_client: reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap(),
        messages: VecDeque::new(),
        catalogs: HashMap::from([(
            "11".into(),
            HashMap::from([
                ("catJAM".into(), bttv_url.into()),
                ("Seven".into(), seventv_url.into()),
            ]),
        )]),
        requested_channels: HashSet::new(),
        badge_auth: None,
        badge_catalogs: HashMap::from([
            (
                Some("11".into()),
                HashMap::from([(
                    ("subscriber".into(), "12".into()),
                    Badge {
                        url: badge_url.into(),
                        title: "Subscriber".into(),
                    },
                )]),
            ),
            (
                None,
                HashMap::from([
                    (
                        ("subscriber".into(), "12".into()),
                        Badge {
                            url: global_badge_url.into(),
                            title: "Global subscriber".into(),
                        },
                    ),
                    (
                        ("moderator".into(), "1".into()),
                        Badge {
                            url: global_badge_url.into(),
                            title: "Moderator".into(),
                        },
                    ),
                ]),
            ),
        ]),
        badge_retry: HashMap::new(),
        images: HashMap::from([
            (twitch_url.into(), ImageState::Ready(twitch)),
            (bttv_url.into(), ImageState::Ready(bttv)),
            (seventv_url.into(), ImageState::Ready(seventv)),
            (badge_url.into(), ImageState::Ready(badge)),
            (global_badge_url.into(), ImageState::Ready(global_badge)),
        ]),
        image_slots: Arc::new(Semaphore::new(1)),
        image_limit_reported: false,
        font_size: DEFAULT_FONT_SIZE,
        show_time: true,
        status: None,
    };
    let (token_sender, token_receiver) = tokio::sync::watch::channel("old-token".to_owned());
    send(
        &app.sender,
        GuiEvent::BadgeAuth("client".into(), token_receiver),
    );
    app.receive_events(&ctx);
    token_sender.send_replace("new-token".into());
    assert_eq!(
        app.badge_auth.as_ref().unwrap().1.borrow().as_str(),
        "new-token"
    );
    let event = serde_json::json!({
        "broadcaster_user_id": "11", "broadcaster_user_name": "Channel",
        "chatter_user_name": "Viewer", "color": "#FF0000",
        "badges": [
            {"set_id": "subscriber", "id": "12"},
            {"set_id": "moderator", "id": "1"},
            {"set_id": "unknown", "id": "1"}
        ],
        "message": {"fragments": [
            {"type": "emote", "text": "Kappa", "emote": {"id": "25"}},
            {"type": "text", "text": " catJAM Seven hello"}
        ]}
    });
    let message = ChatMessage {
        event,
        received_at: chrono::Local::now(),
    };
    let timestamp = format!("[{}] ", message.received_at.format("%H:%M:%S"));
    let input = || egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1600.0, 900.0),
        )),
        ..Default::default()
    };
    let _ = ctx.run(input(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| app.show_message(ui, &message));
    });
    let output = ctx.run(input(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| app.show_message(ui, &message));
    });
    assert!(output.shapes.iter().any(|clipped| matches!(&clipped.shape, egui::Shape::Text(shape) if shape.galley.job.text == timestamp)));
    let unknown_index = output.shapes.iter().position(|clipped| matches!(&clipped.shape, egui::Shape::Text(shape) if shape.galley.job.text == "[unknown] ")).unwrap();
    let viewer_index = output.shapes.iter().position(|clipped| matches!(&clipped.shape, egui::Shape::Text(shape) if shape.galley.job.text == "Viewer")).unwrap();
    assert!(unknown_index < viewer_index);
    for id in [badge_id, global_badge_id] {
        let index = output.shapes.iter()        .position(|clipped| matches!(&clipped.shape, egui::Shape::Rect(rect) if rect.brush.as_ref().is_some_and(|brush| brush.fill_texture_id == id))).expect("badge shape");
        assert!(index < viewer_index);
    }
    for text in ["[Channel] ", "Viewer", "hello"] {
        let shape = output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(shape) if shape.galley.job.text == text => Some(shape),
                _ => None,
            })
            .expect("chat text should be rendered");
        assert_eq!(shape.galley.job.sections[0].format.font_id.size, 20.0);
        if text == "Viewer" {
            assert_eq!(
                shape.galley.job.sections[0].format.color,
                egui::Color32::RED
            );
        } else {
            let color = if text == "[Channel] " {
                shape.galley.job.sections[0].format.color
            } else {
                shape.fallback_color
            };
            assert_eq!(color, MESSAGE_COLOR);
            let background = ctx.style().visuals.panel_fill;
            let linear = |value: u8| {
                let value = f64::from(value) / 255.0;
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            let luminance = |color: egui::Color32| {
                0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
            };
            let contrast = (luminance(color) + 0.05) / (luminance(background) + 0.05);
            assert_eq!(color.r(), color.g());
            assert_eq!(color.g(), color.b());
            assert!(color.r() < 240 && contrast >= 4.5);
        }
    }
    let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
    for id in [badge_id, global_badge_id] {
        let mesh = primitives
            .iter()
            .find_map(|primitive| match &primitive.primitive {
                egui::epaint::Primitive::Mesh(mesh) if mesh.texture_id == id => Some(mesh),
                _ => None,
            })
            .expect("badge should be rendered");
        assert!((mesh.calc_bounds().width() - 18.0).abs() <= 1.0);
    }
    for id in texture_ids {
        let mesh = primitives
            .iter()
            .find_map(|primitive| match &primitive.primitive {
                egui::epaint::Primitive::Mesh(mesh) if mesh.texture_id == id => Some(mesh),
                _ => None,
            })
            .expect("emote should be rendered");
        let bounds = mesh.calc_bounds();
        assert!(
            (bounds.width() - DEFAULT_EMOTE_SIZE).abs() <= 1.0,
            "unexpected emote bounds for {id:?}: {bounds:?}"
        );
        let height = if id == texture_ids[1] {
            DEFAULT_EMOTE_SIZE / 2.0
        } else {
            DEFAULT_EMOTE_SIZE
        };
        assert!((bounds.height() - height).abs() <= 1.0);
    }
    app.show_time = false;
    app.font_size = 30.0;
    let output = ctx.run(input(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| app.show_message(ui, &message));
    });
    assert!(!output.shapes.iter().any(|clipped| matches!(&clipped.shape, egui::Shape::Text(shape) if shape.galley.job.text == timestamp)));
    let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
    for id in texture_ids {
        let mesh = primitives
            .iter()
            .find_map(|primitive| match &primitive.primitive {
                egui::epaint::Primitive::Mesh(mesh) if mesh.texture_id == id => Some(mesh),
                _ => None,
            })
            .expect("emote should be rendered");
        let bounds = mesh.calc_bounds();
        let emote_size = DEFAULT_EMOTE_SIZE * app.font_size / DEFAULT_FONT_SIZE;
        assert!((bounds.width() - emote_size).abs() <= 1.0);
        let height = if id == texture_ids[1] {
            emote_size / 2.0
        } else {
            emote_size
        };
        assert!((bounds.height() - height).abs() <= 1.0);
    }
}

#[tokio::test]
async fn loads_global_and_channel_badges_with_authentication() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        for expected in ["/badges/global", "/badges?broadcaster_id=11"] {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 4096];
            let count = socket.read(&mut request).await.unwrap();
            let request = String::from_utf8_lossy(&request[..count]).to_lowercase();
            assert!(request.starts_with(&format!("get {expected} ")));
            assert!(request.contains("client-id: test-client"));
            assert!(request.contains("authorization: bearer test-token"));
            let body = r#"{"data":[{"set_id":"subscriber","versions":[{"id":"12","image_url_2x":"https://static-cdn.jtvnw.net/badges/v1/test/2","title":"Subscriber"}]}]}"#;
            socket
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
        }
    });
    let client = reqwest::Client::new();
    let base = format!("http://{address}/badges");
    for channel in [None, Some("11")] {
        let catalog = load_badges(&client, &base, "test-client", "test-token", channel)
            .await
            .unwrap();
        let badge = &catalog[&("subscriber".into(), "12".into())];
        assert_eq!(badge.url, "https://static-cdn.jtvnw.net/badges/v1/test/2");
        assert_eq!(badge.title, "Subscriber");
    }
    server.await.unwrap();
}

#[tokio::test]
async fn reports_badge_api_errors_and_rejects_non_twitch_image_urls() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        for (status, body) in [
            ("401 Unauthorized", ""),
            (
                "200 OK",
                r#"{"data":[{"set_id":"vip","versions":[{"id":"1","image_url_2x":"https://example.com/image.png","title":"VIP"}]}]}"#,
            ),
        ] {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 4096];
            assert!(socket.read(&mut request).await.unwrap() > 0);
            socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
        }
    });
    let client = reqwest::Client::new();
    let base = format!("http://{address}/badges");
    let error = load_badges(&client, &base, "client", "test-token", None)
        .await
        .err()
        .unwrap();
    assert!(error.to_string().contains("401"));
    assert!(!format!("{error:#}").contains("test-token"));
    let error = load_badges(&client, &base, "client", "test-token", None)
        .await
        .err()
        .unwrap();
    assert!(error.to_string().contains("Invalid Twitch badge image URL"));
    server.await.unwrap();
}

#[tokio::test]
async fn missing_provider_account_is_not_an_error() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = [0; 1024];
        assert!(socket.read(&mut request).await.unwrap() > 0);
        socket
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
    });
    let client = reqwest::Client::new();
    let result = get_json::<SevenTvChannel>(&client, &format!("http://{address}"), true).await;
    assert!(matches!(result, Ok(None)));
    server.await.unwrap();
}

#[tokio::test]
async fn rejects_oversized_provider_json() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let body = format!(
        r#"{{"data":"{}"}}"#,
        "x".repeat(assets::MAX_PROVIDER_JSON_BYTES)
    );
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = [0; 1024];
        assert!(socket.read(&mut request).await.unwrap() > 0);
        socket
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
    });
    let error =
        get_json::<serde_json::Value>(&reqwest::Client::new(), &format!("http://{address}"), false)
            .await
            .unwrap_err();
    assert_eq!(error.to_string(), tr!(provider_response_too_large));
    server.await.unwrap();
}

#[tokio::test]
async fn downloads_and_decodes_emote_without_blocking_the_ui() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(2, 2)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let body = png.into_inner();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = [0; 1024];
        assert!(socket.read(&mut request).await.unwrap() > 0);
        socket
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        socket.write_all(&body).await.unwrap();
    });
    let (sender, receiver) = std::sync::mpsc::sync_channel(4);
    let mut app = ChatApp {
        receiver,
        sender,
        runtime: Handle::current(),
        client: reqwest::Client::new(),
        image_client: reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap(),
        messages: VecDeque::new(),
        catalogs: HashMap::new(),
        requested_channels: HashSet::new(),
        badge_auth: None,
        badge_catalogs: HashMap::new(),
        badge_retry: HashMap::new(),
        images: HashMap::new(),
        image_slots: Arc::new(Semaphore::new(1)),
        image_limit_reported: false,
        font_size: 14.0,
        show_time: true,
        status: None,
    };
    let url = format!("http://{address}/emote");
    app.request_image(&url);
    let image = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Ok(GuiEvent::Image(received_url, result)) = app.receiver.try_recv() {
                assert_eq!(received_url, url);
                break result.unwrap();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(image.size, [2, 2]);
    server.await.unwrap();
}
