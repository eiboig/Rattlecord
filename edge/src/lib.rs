//! Starts a core as a child process and moves bytes between it and Discord.
//!
//! This side knows as little of Discord as it can, since nothing here is proven. It never edits a payload,
//! and it never decides when to send a request: the core's rate limiter is the only one.

pub mod frame;

use std::{path::PathBuf, process::Stdio, sync::Arc, time::Duration, time::SystemTime};

use anyhow::{Context, Result, bail};
use frame::{FromCore, RateLimit, ToCore};
use futures_util::StreamExt;
use http_body_util::{BodyExt, Full};
use hyper::{
    Method, Request,
    body::Bytes,
    header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue, USER_AGENT},
};
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::TokioExecutor,
};
use serde::Deserialize;
use serde_json::value::RawValue;
use tokio::{
    process::Command,
    signal::unix::{SignalKind, signal},
    sync::mpsc,
    task::JoinSet,
};
use twilight_gateway::{CloseFrame, ConfigBuilder, Intents, Message, Shard, ShardId};

pub const DISCORD_REST: &str = "https://discord.com/api/v10/";

pub struct Settings {
    pub core: PathBuf,
    pub token: String,
    pub intents: Intents,
    pub tick: Duration,
    /// Where the REST API is, with a slash at the end. Tests put a stand-in here.
    pub rest: String,
    /// The URL of a stand-in for Discord's gateway. For tests.
    pub gateway_proxy: Option<String>,
}

/// How many frames may wait for the core. Past that the edge stops reading from Discord.
const QUEUE: usize = 256;

#[derive(Deserialize)]
struct Envelope<'a> {
    op: u8,
    s: Option<u64>,
    #[serde(borrow)]
    t: Option<std::borrow::Cow<'a, str>>,
    #[serde(borrow)]
    d: Option<&'a RawValue>,
}

/// The frame for a gateway message, or `None` for one that isn't an event.
fn event_frame(text: &str) -> Result<Option<ToCore>> {
    let envelope: Envelope = serde_json::from_str(text)?;
    let (0, Some(sequence), Some(name)) = (envelope.op, envelope.s, envelope.t) else {
        return Ok(None);
    };
    let json = envelope.d.map_or("null", RawValue::get);
    Ok(Some(ToCore::GatewayEvent { sequence, name: name.as_bytes().to_vec(), json: json.as_bytes().to_vec() }))
}

/// Discord gives seconds with a fraction. This rounds up, so that the core never waits too little.
fn as_millis(seconds: &str) -> Option<u64> {
    let value: f64 = seconds.trim().parse().ok()?;
    (value >= 0.0 && value < 1e12).then(|| (value * 1000.0).ceil() as u64)
}

fn rate_limit<'a>(headers: impl Iterator<Item = (&'a str, &'a [u8])>) -> RateLimit {
    let mut it = RateLimit::default();
    for (name, value) in headers {
        let Ok(text) = std::str::from_utf8(value) else { continue };
        match name.to_ascii_lowercase().as_str() {
            "x-ratelimit-limit" => it.limit = text.parse().ok(),
            "x-ratelimit-remaining" => it.remaining = text.parse().ok(),
            "x-ratelimit-reset-after" => it.reset_after_ms = as_millis(text),
            "retry-after" => it.retry_after_ms = as_millis(text),
            "x-ratelimit-global" => it.is_global = text == "true",
            "x-ratelimit-bucket" => it.bucket = value.to_vec(),
            _ => {}
        }
    }
    it
}

type Https = Client<hyper_rustls::HttpsConnector<HttpConnector>, Full<Bytes>>;

/// Discord's REST API. This calls hyper itself, since `twilight-http` drops the headers of a 4xx,
/// and the core's rate limiter needs those.
struct Rest {
    client: Https,
    /// It ends in a slash.
    base: String,
    authorization: HeaderValue,
}

/// Longer than Discord takes for any healthy answer.
const REQUEST_LIMIT: Duration = Duration::from_secs(30);

impl Rest {
    fn new(base: String, token: &str) -> Result<Self> {
        // Its replacement needs a provider with a C build, for key exchanges that ring lacks.
        #[allow(deprecated)]
        let connector = hyper_rustls::HttpsConnectorBuilder::new().with_webpki_roots().https_or_http().enable_http1().build();
        let mut authorization = HeaderValue::try_from(format!("Bot {token}")).context("the token has odd characters")?;
        authorization.set_sensitive(true);
        Ok(Self { client: Client::builder(TokioExecutor::new()).build(connector), base, authorization })
    }

    async fn perform(&self, id: u64, method: frame::Method, path: &str, body: Vec<u8>) -> ToCore {
        let answer = tokio::time::timeout(REQUEST_LIMIT, self.send(id, method, path, body)).await;
        answer.unwrap_or_else(|_| bail!("Discord took too long to answer")).unwrap_or_else(|error| ToCore::HttpResult {
            id,
            status: 0,
            rate_limit: RateLimit::default(),
            body: format!("{error:#}").into_bytes(),
        })
    }

    async fn send(&self, id: u64, method: frame::Method, path: &str, body: Vec<u8>) -> Result<ToCore> {
        let method = match method {
            frame::Method::Get => Method::GET,
            frame::Method::Post => Method::POST,
            frame::Method::Put => Method::PUT,
            frame::Method::Patch => Method::PATCH,
            frame::Method::Delete => Method::DELETE,
        };
        let request = Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.base))
            .header(AUTHORIZATION, self.authorization.clone())
            .header(USER_AGENT, concat!("DiscordBot (https://github.com/eiboig/Rattlecord, ", env!("CARGO_PKG_VERSION"), ")"))
            .header(CONTENT_TYPE, "application/json")
            .body(Full::from(body))?;
        let response = self.client.request(request).await?;
        let status = response.status().as_u16();
        let rate_limit = rate_limit(response.headers().iter().map(|(name, value)| (name.as_str(), value.as_bytes())));
        let body = response.into_body().collect().await?.to_bytes().to_vec();
        Ok(ToCore::HttpResult { id, status, rate_limit, body })
    }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |it| it.as_millis() as u64)
}

/// Runs until the core asks to stop, or either side ends.
pub async fn run(settings: Settings) -> Result<()> {
    let mut child = Command::new(&settings.core)
        // The core never needs the token, since this side adds it to each request.
        .env_remove("DISCORD_TOKEN")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("can't start the core {}", settings.core.display()))?;
    let mut core_input = child.stdin.take().expect("stdin is piped");
    let mut core_output = child.stdout.take().expect("stdout is piped");

    let rest = Arc::new(Rest::new(settings.rest, &settings.token)?);

    let mut config = ConfigBuilder::new(settings.token, settings.intents);
    if let Some(proxy) = settings.gateway_proxy {
        config = config.proxy_url(proxy);
    }
    let mut shard = Shard::with_config(ShardId::ONE, config.build());
    let sender = shard.sender();

    let (to_core, mut waiting) = mpsc::channel::<ToCore>(QUEUE);
    to_core.send(ToCore::Hello { version: frame::VERSION }).await?;

    let mut writing = tokio::spawn(async move {
        while let Some(it) = waiting.recv().await {
            match it.encode() {
                Ok(_) => {
                    // The core counts from the last time that it was told, so an old one would open a rate limit early.
                    if matches!(it, ToCore::GatewayEvent { .. } | ToCore::HttpResult { .. }) {
                        frame::write(&mut core_input, &ToCore::Tick { now_ms: now_ms() }).await?;
                    }
                    frame::write(&mut core_input, &it).await?
                }
                Err(error) => tracing::warn!(%error, "dropped a frame"),
            }
        }
        anyhow::Ok(())
    });

    let ticks = to_core.clone();
    let mut ticking = tokio::spawn(async move {
        let mut beat = tokio::time::interval(settings.tick);
        loop {
            beat.tick().await;
            if ticks.send(ToCore::Tick { now_ms: now_ms() }).await.is_err() {
                return;
            }
        }
    });

    // Reading a frame isn't cancel safe, so it has a task of its own.
    let (commands, mut from_core) = mpsc::channel::<FromCore>(QUEUE);
    let reading = tokio::spawn(async move {
        while let Some(it) = frame::read(&mut core_output).await? {
            if commands.send(it).await.is_err() {
                break;
            }
        }
        anyhow::Ok(())
    });

    // What `docker stop` and systemd send.
    let mut asked_to_stop = signal(SignalKind::terminate())?;
    let mut requests = JoinSet::new();
    let outcome = loop {
        tokio::select! {
            command = from_core.recv() => match command {
                Some(FromCore::HttpRequest { id, method, path, route, body }) => {
                    tracing::debug!(id, route, "request");
                    let (rest, results) = (rest.clone(), to_core.clone());
                    requests.spawn(async move {
                        let _ = results.send(rest.perform(id, method, &path, body).await).await;
                    });
                }
                Some(FromCore::GatewaySend { op, json }) => {
                    let json = String::from_utf8_lossy(&json);
                    if let Err(error) = sender.send(format!(r#"{{"op":{op},"d":{json}}}"#)) {
                        tracing::warn!(%error, "the gateway took no command");
                    }
                }
                Some(FromCore::Shutdown) => break Ok(()),
                None => break match reading.await? {
                    Ok(()) => Err(anyhow::anyhow!("the core ended without asking to")),
                    Err(error) => Err(error.context("the core sent a bad frame")),
                },
            },
            message = shard.next() => match message {
                Some(Ok(Message::Text(text))) => match event_frame(&text) {
                    Ok(Some(event)) => to_core.send(event).await?,
                    Ok(None) => {}
                    Err(error) => tracing::warn!(%error, "dropped a gateway message"),
                },
                Some(Ok(Message::Close(why))) => tracing::info!(?why, "the gateway closed"),
                Some(Err(error)) => tracing::warn!(%error, "gateway"),
                None => break Err(anyhow::anyhow!("Discord refused the session, so check the token and intents")),
            },
            it = &mut writing => break match it? {
                Ok(()) => Ok(()),
                Err(error) => Err(error.context("the core stopped reading")),
            },
            Some(_) = requests.join_next() => {}
            _ = tokio::signal::ctrl_c() => break Ok(()),
            _ = asked_to_stop.recv() => break Ok(()),
        }
    };

    ticking.abort();
    let _ = (&mut ticking).await;
    shard.close(CloseFrame::NORMAL);
    let closing = async { while let Some(Ok(it)) = shard.next().await { if it.is_close() { break } } };
    let _ = tokio::time::timeout(Duration::from_secs(5), closing).await;
    // The core sees the end of its input once every sender is gone.
    requests.shutdown().await;
    drop(to_core);
    match tokio::time::timeout(Duration::from_secs(5), child.wait()).await {
        Ok(status) => {
            let status = status?;
            if outcome.is_ok() && !status.success() {
                bail!("the core failed: {status}");
            }
        }
        Err(_) => tracing::warn!("the core didn't stop, so it is killed"),
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_keep_their_bytes() {
        let text = r#"{"t":"MESSAGE_CREATE","s":3,"op":0,"d":{"content" :  "\u0041"}}"#;
        assert_eq!(
            event_frame(text).unwrap(),
            Some(ToCore::GatewayEvent {
                sequence: 3,
                name: b"MESSAGE_CREATE".to_vec(),
                json: br#"{"content" :  "\u0041"}"#.to_vec()
            })
        );
        assert_eq!(event_frame(r#"{"t":null,"s":null,"op":11,"d":null}"#).unwrap(), None);
    }

    #[test]
    fn headers_round_up() {
        let headers = [("X-RateLimit-Reset-After", b"0.0001".as_slice()), ("x-ratelimit-limit", b"5"), ("retry-after", b"-1")];
        let it = rate_limit(headers.into_iter());
        assert_eq!((it.reset_after_ms, it.limit, it.retry_after_ms), (Some(1), Some(5), None));
    }
}
