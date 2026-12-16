use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

async fn validate_mock(status: &str, body: &str, client_id: &str) -> Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = vec![0; 8192];
        let count = socket.read(&mut request).await.unwrap();
        let headers = String::from_utf8_lossy(&request[..count]).to_ascii_lowercase();
        assert!(headers.contains("authorization: bearer test-token"));
        socket.write_all(response.as_bytes()).await.unwrap();
    });
    let result = validate_token_with_url(
        &Client::new(),
        "test-token",
        client_id,
        &format!("http://{address}/validate"),
    )
    .await;
    server.await.unwrap();
    result
}

#[test]
fn validates_token_identity_and_client() {
    let token = || TokenInfo {
        client_id: "client".into(),
        user_id: Some("user".into()),
    };
    assert_eq!(token().user_id_for_client("client").unwrap(), "user");
    assert!(token().user_id_for_client("other").is_err());
    assert!(
        TokenInfo {
            client_id: "client".into(),
            user_id: None
        }
        .user_id_for_client("client")
        .is_err()
    );
}

#[tokio::test]
async fn validates_twitch_http_responses_without_exposing_token() {
    let valid = r#"{"client_id":"client","user_id":"user"}"#;
    assert_eq!(
        validate_mock("200 OK", valid, "client").await.unwrap(),
        "user"
    );
    let unauthorized = validate_mock("401 Unauthorized", "{}", "client")
        .await
        .unwrap_err();
    let message = format!("{unauthorized:#}");
    assert!(message.contains("401"));
    assert!(!message.contains("test-token"));
    assert!(validate_mock("200 OK", valid, "other").await.is_err());
    assert!(
        validate_mock(
            "200 OK",
            r#"{"client_id":"client","user_id":null}"#,
            "client"
        )
        .await
        .is_err()
    );
    let unavailable = validate_mock("503 Service Unavailable", "{}", "client")
        .await
        .unwrap_err();
    assert!(format!("{unavailable:#}").contains("503"));
}

#[tokio::test]
async fn unauthorized_subscription_does_not_stop_public_events() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        for status in ["401 Unauthorized", "202 Accepted"] {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = vec![0; 8192];
            let count = socket.read(&mut request).await.unwrap();
            assert!(count > 0);
            socket
                .write_all(
                    format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .as_bytes(),
                )
                .await
                .unwrap();
        }
    });
    let wanted = [
        Subscription {
            username: "alice".into(),
            event_type: "channel.subscribe".into(),
            version: "1".into(),
            condition: json!({"broadcaster_user_id": "11"}),
        },
        Subscription {
            username: "bob".into(),
            event_type: "stream.online".into(),
            version: "1".into(),
            condition: json!({"broadcaster_user_id": "22"}),
        },
    ];
    let client = Client::new();
    let url = format!("http://{address}/subscriptions");
    let denied = subscribe(&client, &url, "token", "session", "client", &wanted[0]).await;
    let allowed = subscribe(&client, &url, "token", "session", "client", &wanted[1]).await;
    server.await.unwrap();
    assert!(denied.is_err());
    assert!(allowed.is_ok());
}
