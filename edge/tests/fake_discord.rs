//! Runs the real edge against a stand-in for Discord. `RATTLECORD_CORE` names another core to test,
//! which only has to answer: `!stop` is a command of the stub alone.

use std::{env, sync::Arc, time::Duration};

use futures_util::{SinkExt, StreamExt};
use rattlecord_edge::{Settings, run};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::Notify,
    time::timeout,
};
use tokio_websockets::{Message, ServerBuilder};

/// Answers one request, and gives its head and body.
async fn serve_one(listener: &TcpListener, answer: &str) -> (String, String) {
    let (mut stream, _) = listener.accept().await.unwrap();
    let mut seen = Vec::new();
    loop {
        let mut buffer = [0; 1024];
        let count = stream.read(&mut buffer).await.unwrap();
        assert!(count > 0, "the request ended early");
        seen.extend(&buffer[..count]);
        let text = String::from_utf8_lossy(&seen).into_owned();
        let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
        let head = head.to_ascii_lowercase();
        let size: usize = head.lines().find_map(|it| it.strip_prefix("content-length: ")).map_or(0, |it| it.parse().unwrap());
        if body.len() >= size {
            stream.write_all(answer.as_bytes()).await.unwrap();
            return (text.split_once("\r\n").unwrap().0.to_owned() + "\n" + &head, body.to_owned());
        }
    }
}

fn message(sequence: u64, content: &str) -> Message {
    Message::text(format!(
        r#"{{"t":"MESSAGE_CREATE","s":{sequence},"op":0,"d":{{"id":"{sequence}","channel_id":"41771983423143937","content":"{content}","author":{{"id":"80351110224678912","username":"someone"}}}}}}"#
    ))
}

#[tokio::test]
async fn answers_a_ping_and_stops() {
    let gateway = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let rest = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let settings = Settings {
        core: env::var_os("RATTLECORD_CORE").unwrap_or_else(|| env!("CARGO_BIN_EXE_stub-core").into()).into(),
        token: "a-token".into(),
        intents: twilight_gateway::Intents::GUILD_MESSAGES,
        tick: Duration::from_millis(20),
        rest: format!("http://{}/api/v10/", rest.local_addr().unwrap()),
        gateway_proxy: Some(format!("ws://{}", gateway.local_addr().unwrap())),
    };

    let answered = Arc::new(Notify::new());
    let has_answered = answered.clone();
    let server = tokio::spawn(async move {
        let (stream, _) = gateway.accept().await.unwrap();
        let (_, mut socket) = ServerBuilder::new().accept(stream).await.unwrap();
        socket.send(Message::text(r#"{"t":null,"s":null,"op":10,"d":{"heartbeat_interval":41250}}"#)).await.unwrap();
        // Heartbeats may come before the identify.
        loop {
            let it = socket.next().await.unwrap().unwrap();
            let it: serde_json::Value = serde_json::from_str(it.as_text().unwrap()).unwrap();
            if it["op"] == 2 {
                assert_eq!(it["d"]["token"], "Bot a-token");
                break;
            }
        }
        let ready = r#"{"t":"READY","s":1,"op":0,"d":{"v":10,"session_id":"s","resume_gateway_url":"wss://unused.invalid","user":{"id":"7","username":"bot","bot":true}}}"#;
        socket.send(Message::text(ready)).await.unwrap();
        socket.send(message(2, "hello")).await.unwrap();
        socket.send(Message::text(r#"{"t":"A_NEW_EVENT","s":3,"op":0,"d":[1,2.5e3,null]}"#)).await.unwrap();
        socket.send(message(4, "!ping")).await.unwrap();
        has_answered.notified().await;
        socket.send(message(5, "!stop")).await.unwrap();
        while let Some(Ok(_)) = socket.next().await {}
    });

    let edge = tokio::spawn(run(settings));
    let answer = "HTTP/1.1 200 OK\r\nx-ratelimit-limit: 5\r\nx-ratelimit-remaining: 4\r\nx-ratelimit-reset-after: 1.0\r\nx-ratelimit-bucket: abc\r\ncontent-length: 2\r\n\r\n{}";
    let (head, body) = timeout(Duration::from_secs(20), serve_one(&rest, answer)).await.expect("no request came");
    assert!(head.starts_with("POST /api/v10/channels/41771983423143937/messages "), "{head}");
    assert!(head.contains("authorization: bot a-token"), "{head}");
    let body: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["content"], "pong");

    if env::var_os("RATTLECORD_CORE").is_some() {
        edge.abort();
        server.abort();
        return;
    }
    answered.notify_one();
    timeout(Duration::from_secs(20), edge).await.expect("it didn't stop").unwrap().unwrap();
    server.abort();
}
