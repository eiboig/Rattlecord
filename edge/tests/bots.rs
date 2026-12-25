//! Runs the example bots through the real edge, against a stand-in for Discord that enforces rate limits.
//!
//! `RATTLECORD_PING_BOT` and `RATTLECORD_SLASH_BOT` name the built bots, and a test without its bot is skipped.

use std::{
    collections::HashMap,
    env,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use futures_util::{SinkExt, StreamExt};
use rattlecord_edge::{Settings, run};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
};
use tokio_websockets::{Message, ServerBuilder};

const WINDOW: Duration = Duration::from_millis(700);
const LIMIT: u32 = 5;

struct Seen {
    at: Instant,
    line: String,
    body: Value,
    status: u16,
}

#[derive(Default)]
struct Discord {
    seen: Vec<Seen>,
    windows: HashMap<String, (Instant, u32)>,
    /// How many requests to refuse, whatever the limits say.
    refuse: u32,
}

impl Discord {
    fn answer(&mut self, line: String, body: &[u8]) -> String {
        let now = Instant::now();
        let window = self.windows.entry(line.clone()).or_insert((now, 0));
        if now - window.0 >= WINDOW {
            *window = (now, 0);
        }
        let left = (WINDOW - (now - window.0)).as_secs_f64();
        let refused = self.refuse > 0;
        let status = if refused || window.1 >= LIMIT { 429 } else { 200 };
        self.refuse -= u32::from(refused);
        window.1 += u32::from(status == 200);
        let remaining = LIMIT - window.1;
        let retry = if status == 429 { format!("retry-after: {left:.3}\r\n") } else { String::new() };
        self.seen.push(Seen { at: now, line, body: serde_json::from_slice(body).unwrap(), status });
        format!(
            "HTTP/1.1 {status} X\r\nx-ratelimit-limit: {LIMIT}\r\nx-ratelimit-remaining: {remaining}\r\nx-ratelimit-reset-after: {left:.3}\r\n{retry}content-length: 2\r\n\r\n{{}}"
        )
    }
}

async fn serve(mut stream: TcpStream, discord: Arc<Mutex<Discord>>) {
    let mut data = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        let Some(end) = data.windows(4).position(|it| it == b"\r\n\r\n") else {
            match stream.read(&mut buffer).await {
                Ok(count) if count > 0 => data.extend(&buffer[..count]),
                _ => return,
            }
            continue;
        };
        let head = String::from_utf8(data[..end].to_vec()).unwrap();
        let size: usize = head.lines().find_map(|it| it.to_ascii_lowercase().strip_prefix("content-length: ").map(str::to_owned)).map_or(0, |it| it.parse().unwrap());
        while data.len() < end + 4 + size {
            let count = stream.read(&mut buffer).await.unwrap();
            assert!(count > 0);
            data.extend(&buffer[..count]);
        }
        let line = head.lines().next().unwrap().trim_end_matches(" HTTP/1.1").replace("/api/v10/", "");
        let answer = discord.lock().unwrap().answer(line, &data[end + 4..end + 4 + size]);
        data.drain(..end + 4 + size);
        if stream.write_all(answer.as_bytes()).await.is_err() {
            return;
        }
    }
}

struct Run {
    discord: Arc<Mutex<Discord>>,
    events: mpsc::UnboundedSender<(&'static str, Value)>,
}

impl Run {
    /// Starts a bot. It is `None` if the variable that names it isn't set.
    async fn start(variable: &str) -> Option<Self> {
        let Some(core) = env::var_os(variable) else {
            eprintln!("skipped, since {variable} isn't set");
            return None;
        };
        let gateway = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let rest = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let settings = Settings {
            core: core.into(),
            token: "a-token".into(),
            intents: twilight_gateway::Intents::GUILDS,
            tick: Duration::from_millis(100),
            rest: format!("http://{}/api/v10/", rest.local_addr().unwrap()),
            gateway_proxy: Some(format!("ws://{}", gateway.local_addr().unwrap())),
        };
        let discord = Arc::new(Mutex::new(Discord::default()));
        let shared = discord.clone();
        tokio::spawn(async move {
            loop {
                let (stream, _) = rest.accept().await.unwrap();
                tokio::spawn(serve(stream, shared.clone()));
            }
        });
        let (events, mut waiting) = mpsc::unbounded_channel::<(&'static str, Value)>();
        tokio::spawn(async move {
            let (stream, _) = gateway.accept().await.unwrap();
            let (_, mut socket) = ServerBuilder::new().accept(stream).await.unwrap();
            socket.send(Message::text(r#"{"t":null,"s":null,"op":10,"d":{"heartbeat_interval":41250}}"#)).await.unwrap();
            loop {
                let it: Value = serde_json::from_str(socket.next().await.unwrap().unwrap().as_text().unwrap()).unwrap();
                if it["op"] == 2 {
                    break;
                }
            }
            let ready = json!({"v": 10, "session_id": "s", "resume_gateway_url": "wss://unused.invalid",
                "user": {"id": "7", "username": "bot", "bot": true}, "application": {"id": "77", "flags": 0}});
            socket.send(Message::text(json!({"t": "READY", "s": 1, "op": 0, "d": ready}).to_string())).await.unwrap();
            let mut sequence = 1;
            while let Some((name, data)) = waiting.recv().await {
                sequence += 1;
                socket.send(Message::text(json!({"t": name, "s": sequence, "op": 0, "d": data}).to_string())).await.unwrap();
            }
        });
        tokio::spawn(async move { run(settings).await.unwrap() });
        Some(Self { discord, events })
    }

    fn ping(&self, channel: u64) {
        self.events.send(("MESSAGE_CREATE", json!({"id": "2", "channel_id": channel.to_string(), "content": "!ping",
            "author": {"id": "80351110224678912", "username": "someone"}}))).unwrap();
    }

    /// Waits until this many requests were carried out, and gives all that came.
    async fn wait_for(&self, count: usize) -> Vec<Seen> {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            {
                let mut discord = self.discord.lock().unwrap();
                if discord.seen.iter().filter(|it| it.status == 200).count() >= count {
                    return std::mem::take(&mut discord.seen);
                }
                let seen = discord.seen.iter().map(|it| (&it.line, it.status)).collect::<Vec<_>>();
                assert!(Instant::now() < end, "wanted {count}, and got {seen:?}");
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

fn use_command(id: u64, token: &str, data: Value) -> (&'static str, Value) {
    ("INTERACTION_CREATE", json!({"id": id.to_string(), "application_id": "77", "type": 2, "version": 1, "token": token,
        "guild_id": "8", "channel_id": "9", "data": data, "member": {"permissions": "2147483647", "roles": [], "user": {"id": "5"}}}))
}

#[tokio::test]
async fn slash_commands_are_declared_and_answered() {
    let Some(run) = Run::start("RATTLECORD_SLASH_BOT").await else { return };
    let seen = run.wait_for(1).await;
    assert_eq!(seen[0].line, "PUT applications/77/commands");
    assert_eq!(seen[0].body[1], json!({"name": "echo", "description": "Say something back, to you alone",
        "options": [{"type": 3, "name": "text", "description": "What to say", "required": true}]}));

    run.events.send(use_command(100, "aW50-_1=", json!({"id": "1", "name": "ping", "type": 1}))).unwrap();
    let seen = run.wait_for(1).await;
    assert_eq!(seen[0].line, "POST interactions/100/aW50-_1=/callback");
    assert_eq!(seen[0].body, json!({"type": 4, "data": {"content": "pong", "allowed_mentions": {"parse": []}, "flags": 0}}));

    // Text that tries to leave its place in the JSON.
    let text = "\"}, \"tts\": true, \\ \u{1}\u{1f}\n@everyone 🦛";
    let data = json!({"id": "1", "name": "echo", "type": 1, "options": [{"name": "text", "type": 3, "value": text}]});
    run.events.send(use_command(101, "b", data)).unwrap();
    let seen = run.wait_for(1).await;
    assert_eq!(seen[0].body, json!({"type": 4, "data": {"content": text, "allowed_mentions": {"parse": []}, "flags": 64}}));

    // Tokens that would lead elsewhere are refused, and the bot lives on.
    for token in ["", "..", "a/../../b", "a?b", "a b"] {
        run.events.send(use_command(102, token, json!({"id": "1", "name": "ping", "type": 1}))).unwrap();
    }
    run.events.send(use_command(103, "c", json!({"id": "1", "name": "ping", "type": 1}))).unwrap();
    let seen = run.wait_for(1).await;
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].line, "POST interactions/103/c/callback");
}

#[tokio::test]
async fn a_flood_gets_no_429() {
    let Some(run) = Run::start("RATTLECORD_PING_BOT").await else { return };
    for _ in 0..25 {
        for channel in 1..=3 {
            run.ping(channel);
        }
    }
    let seen = run.wait_for(75).await;
    assert_eq!(seen.iter().filter(|it| it.status == 429).count(), 0);
    // Then each window was used well: 25 requests need 5 windows, and the first answer of each has to be awaited.
    let took = seen.last().unwrap().at - seen[0].at;
    assert!(took < WINDOW * 7, "{took:?}");
}

#[tokio::test]
async fn the_whole_bot_keeps_to_50_a_second() {
    let Some(run) = Run::start("RATTLECORD_PING_BOT").await else { return };
    for channel in 1..=120 {
        run.ping(channel);
    }
    let times: Vec<Instant> = run.wait_for(120).await.iter().map(|it| it.at).collect();
    // The core counts when requests start, and they take some milliseconds more or less to arrive.
    let second = Duration::from_millis(950);
    for (i, start) in times.iter().enumerate() {
        let count = times[i..].iter().filter(|it| **it - *start < second).count();
        assert!(count <= 50, "{count}");
    }
}

#[tokio::test]
async fn a_refused_request_is_sent_again() {
    let Some(run) = Run::start("RATTLECORD_PING_BOT").await else { return };
    run.discord.lock().unwrap().refuse = 2;
    run.ping(1);
    let seen = run.wait_for(1).await;
    assert_eq!(seen.iter().map(|it| it.status).collect::<Vec<_>>(), [429, 429, 200]);
    assert!(seen.iter().all(|it| it.body["content"] == "pong"));
}
