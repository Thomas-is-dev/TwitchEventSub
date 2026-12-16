use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[cfg(windows)]
#[test]
fn stores_and_reads_rotated_tokens_in_windows_credential_manager() {
    let account = format!(
        "test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let store = TokenStore::CredentialManager(account.clone());
    let tokens = StoredTokens {
        client_id: account.clone(),
        source_refresh_token: "test-source".into(),
        access_token: "test-access".into(),
        refresh_token: "test-refresh".into(),
    };
    store.save(&tokens).unwrap();
    let loaded = store.load("test-source", &account);
    let cleanup = keyring::Entry::new("twitch-events", &account)
        .unwrap()
        .delete_credential();
    assert_eq!(loaded.unwrap().unwrap().access_token, "test-access");
    cleanup.unwrap();
}

#[cfg(windows)]
#[test]
fn migrates_matching_legacy_tokens_and_removes_the_file() {
    let account = format!(
        "migration-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let path = std::env::temp_dir().join(format!("{account}.json"));
    let tokens = StoredTokens {
        client_id: account.clone(),
        source_refresh_token: "test-source".into(),
        access_token: "test-access".into(),
        refresh_token: "test-refresh".into(),
    };
    save_tokens(&path, &tokens).unwrap();
    let store = TokenStore::CredentialManager(account.clone());
    let loaded = store
        .load_credential(&account, "test-source", &account, &path)
        .unwrap()
        .unwrap();
    let entry = keyring::Entry::new("twitch-events", &account).unwrap();
    let saved = entry.get_password();
    let cleanup = entry.delete_credential();
    assert_eq!(loaded.access_token, "test-access");
    assert_eq!(
        serde_json::from_str::<StoredTokens>(&saved.unwrap())
            .unwrap()
            .refresh_token,
        "test-refresh"
    );
    assert!(!path.exists());
    cleanup.unwrap();
}

#[cfg(windows)]
#[test]
fn removes_matching_legacy_file_when_credential_already_exists() {
    let account = format!(
        "existing-credential-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let path = std::env::temp_dir().join(format!("{account}.json"));
    let tokens = StoredTokens {
        client_id: account.clone(),
        source_refresh_token: "test-source".into(),
        access_token: "test-access".into(),
        refresh_token: "test-refresh".into(),
    };
    save_tokens(&path, &tokens).unwrap();
    let store = TokenStore::CredentialManager(account.clone());
    store.save(&tokens).unwrap();
    let loaded = store
        .load_credential(&account, "test-source", &account, &path)
        .unwrap()
        .unwrap();
    let cleanup = keyring::Entry::new("twitch-events", &account)
        .unwrap()
        .delete_credential();
    assert_eq!(loaded.access_token, "test-access");
    assert!(!path.exists());
    cleanup.unwrap();
}

#[tokio::test]
async fn refreshes_only_after_401_and_persists_rotated_tokens() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        for step in 0..4 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut data = Vec::new();
            let mut buffer = [0; 4096];
            loop {
                let count = socket.read(&mut buffer).await.unwrap();
                assert!(count > 0);
                data.extend_from_slice(&buffer[..count]);
                if let Some(end) = data.windows(4).position(|part| part == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&data[..end]).to_ascii_lowercase();
                    let length = headers
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length: "))
                        .map(|value| value.parse::<usize>().unwrap())
                        .unwrap_or(0);
                    if data.len() >= end + 4 + length {
                        break;
                    }
                }
            }
            let request = String::from_utf8(data).unwrap();
            let (status, body) = match step {
                0 => {
                    assert!(
                        request
                            .to_ascii_lowercase()
                            .contains("authorization: bearer old-access")
                    );
                    ("401 Unauthorized", "{}")
                }
                1 => {
                    assert!(request.contains("refresh_token=old%2Brefresh%26value"));
                    assert!(request.contains("client_secret=example-secret"));
                    (
                        "200 OK",
                        r#"{"access_token":"new-access","refresh_token":"new-refresh"}"#,
                    )
                }
                2 => {
                    assert!(
                        request
                            .to_ascii_lowercase()
                            .contains("authorization: bearer new-access")
                    );
                    ("503 Service Unavailable", "{}")
                }
                _ => {
                    assert!(
                        request
                            .to_ascii_lowercase()
                            .contains("authorization: bearer new-access")
                    );
                    ("200 OK", r#"{"client_id":"client","user_id":"user"}"#)
                }
            };
            socket.write_all(format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            ).as_bytes()).await.unwrap();
        }
    });
    let path = std::env::temp_dir().join(format!(
        "twitch-test-tokens-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut auth = Auth::new(
        "client".into(),
        "old-access".into(),
        Some("old+refresh&value".into()),
        Some("example-secret".into()),
        path.clone(),
    )
    .unwrap();
    let base = format!("http://{address}");
    let error = auth
        .validate_with_urls(
            &Client::new(),
            &format!("{base}/validate"),
            &format!("{base}/token"),
        )
        .await
        .unwrap_err();
    assert!(subscriptions::is_transient(&error));
    let (user_id, refreshed) = auth
        .validate_with_urls(
            &Client::new(),
            &format!("{base}/validate"),
            &format!("{base}/token"),
        )
        .await
        .unwrap();
    server.await.unwrap();
    assert_eq!(user_id, "user");
    assert!(refreshed);
    assert_eq!(auth.access_token(), "new-access");
    let restored = Auth::new(
        "client".into(),
        "old-access".into(),
        Some("old+refresh&value".into()),
        None,
        path.clone(),
    )
    .unwrap();
    assert_eq!(restored.access_token(), "new-access");
    assert_eq!(restored.refresh_token.as_deref(), Some("new-refresh"));
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn ignores_rotated_tokens_for_a_different_authorization() {
    let path = std::env::temp_dir().join(format!(
        "twitch-test-other-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    save_tokens(
        &path,
        &StoredTokens {
            client_id: "client".into(),
            source_refresh_token: "first".into(),
            access_token: "stored".into(),
            refresh_token: "rotated".into(),
        },
    )
    .unwrap();
    save_tokens(
        &path,
        &StoredTokens {
            client_id: "client".into(),
            source_refresh_token: "first".into(),
            access_token: "updated".into(),
            refresh_token: "rotated-again".into(),
        },
    )
    .unwrap();
    let restored = Auth::new(
        "client".into(),
        "old".into(),
        Some("first".into()),
        None,
        path.clone(),
    )
    .unwrap();
    assert_eq!(restored.access_token(), "updated");
    let auth = Auth::new(
        "client".into(),
        "new".into(),
        Some("second".into()),
        None,
        path.clone(),
    )
    .unwrap();
    assert_eq!(auth.access_token(), "new");
    std::fs::remove_file(&path).unwrap();
}
