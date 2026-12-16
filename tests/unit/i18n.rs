use super::*;

#[test]
fn selects_first_supported_locale_or_english() {
    assert_eq!(select_language(["fr-FR"]), Language::French);
    assert_eq!(select_language(["FR_ca.UTF-8"]), Language::French);
    assert_eq!(select_language(["en-GB", "fr-FR"]), Language::English);
    assert_eq!(select_language(["de-DE", "fr-CA"]), Language::French);
    assert_eq!(select_language(["de-DE", "es-ES"]), Language::English);
    assert_eq!(select_language([]), Language::English);
}

#[test]
fn selects_translation() {
    assert_eq!(tr_in!(Language::English, stream_online), "STREAM ONLINE");
    assert_eq!(tr_in!(Language::French, stream_online), "STREAM EN DIRECT");
    assert_eq!(
        tr_in!(Language::English, channel, "example"),
        "Channel example"
    );
    assert_eq!(
        tr_in!(Language::French, channel, "example"),
        "Chaîne example"
    );
    assert_eq!(
        tr_in!(Language::English, eventsub_message, "notification", "{}"),
        "EventSub message (notification): {}"
    );
    assert_eq!(
        tr_in!(Language::French, eventsub_message, "notification", "{}"),
        "Message EventSub (notification) : {}"
    );
}
