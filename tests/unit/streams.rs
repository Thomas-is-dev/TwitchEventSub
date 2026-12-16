use super::*;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[tokio::test]
async fn reports_online_and_offline_without_duplicate_channels() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = [0; 8192];
        let count = socket.read(&mut request).await.unwrap();
        let request = String::from_utf8_lossy(&request[..count]);
        assert!(request.contains("user_login=alice"));
        assert!(request.contains("user_login=bob"));
        assert!(request.contains("first=100"));
        let body = r#"{"data":[{"user_login":"alice"}]}"#;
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
    let subscription = |name: &str| Subscription {
        username: name.into(),
        event_type: "stream.online".into(),
        version: "1".into(),
        condition: json!({}),
    };
    let wanted = [
        subscription("alice"),
        subscription("bob"),
        subscription("alice"),
    ];
    let states = initial_states(&reqwest::Client::new(), &url, "token", "client", &wanted)
        .await
        .unwrap();
    assert_eq!(states, vec![("alice".into(), true), ("bob".into(), false)]);
    server.await.unwrap();
}

#[tokio::test]
async fn api_failure_is_not_reported_as_offline() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = [0; 8192];
        assert!(socket.read(&mut request).await.unwrap() > 0);
        socket.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
    });
    let wanted = [Subscription {
        username: "alice".into(),
        event_type: "stream.online".into(),
        version: "1".into(),
        condition: json!({}),
    }];
    assert!(
        initial_states(&reqwest::Client::new(), &url, "token", "client", &wanted)
            .await
            .is_err()
    );
    server.await.unwrap();
}
