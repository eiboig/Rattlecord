//! The pipe's format, which `docs/PROTOCOL.md` describes. Integers are big-endian.
//!
//! A frame is a `u32` length, a `u8` kind and a payload. The length counts only the payload.

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Both sides send nothing larger, and take nothing larger.
pub const MAX_PAYLOAD: usize = 16 * 1024 * 1024;
/// The first frame of a run names this. Change it with any change of the format.
pub const VERSION: u16 = 1;

#[derive(Debug, PartialEq, Eq)]
pub enum FrameError {
    TooLarge(usize),
    UnknownKind(u8),
    BadPayload(&'static str),
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge(size) => write!(f, "a payload of {size} bytes is over the limit of {MAX_PAYLOAD}"),
            Self::UnknownKind(kind) => write!(f, "no frame has kind {kind}"),
            Self::BadPayload(what) => write!(f, "malformed payload: {what}"),
        }
    }
}

impl std::error::Error for FrameError {}

/// What Discord's headers said about a rate limit. A header that was missing is `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RateLimit {
    pub limit: Option<u32>,
    pub remaining: Option<u32>,
    pub reset_after_ms: Option<u64>,
    pub retry_after_ms: Option<u64>,
    pub is_global: bool,
    /// Empty if the header was missing.
    pub bucket: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToCore {
    Hello { version: u16 },
    GatewayEvent { sequence: u64, name: Vec<u8>, json: Vec<u8> },
    /// `status` is 0 if there was no response, and then `body` says why.
    HttpResult { id: u64, status: u16, rate_limit: RateLimit, body: Vec<u8> },
    Tick { now_ms: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get = 0,
    Post = 1,
    Put = 2,
    Patch = 3,
    Delete = 4,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FromCore {
    HttpRequest { id: u64, method: Method, path: String, route: String, body: Vec<u8> },
    GatewaySend { op: u8, json: Vec<u8> },
    Shutdown,
}

fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend((bytes.len() as u32).to_be_bytes());
    out.extend(bytes);
}

impl ToCore {
    /// The whole frame, header included.
    pub fn encode(&self) -> Result<Vec<u8>, FrameError> {
        let mut out = vec![0; 5];
        match self {
            Self::Hello { version } => {
                out[4] = 0;
                out.extend(version.to_be_bytes());
            }
            Self::GatewayEvent { sequence, name, json } => {
                out[4] = 1;
                out.extend(sequence.to_be_bytes());
                put_bytes(&mut out, name);
                out.extend(json);
            }
            Self::HttpResult { id, status, rate_limit: it, body } => {
                out[4] = 2;
                out.extend(id.to_be_bytes());
                out.extend(status.to_be_bytes());
                let present = u8::from(it.limit.is_some())
                    | u8::from(it.remaining.is_some()) << 1
                    | u8::from(it.reset_after_ms.is_some()) << 2
                    | u8::from(it.retry_after_ms.is_some()) << 3
                    | u8::from(it.is_global) << 4;
                out.push(present);
                out.extend(it.limit.unwrap_or(0).to_be_bytes());
                out.extend(it.remaining.unwrap_or(0).to_be_bytes());
                out.extend(it.reset_after_ms.unwrap_or(0).to_be_bytes());
                out.extend(it.retry_after_ms.unwrap_or(0).to_be_bytes());
                put_bytes(&mut out, &it.bucket);
                out.extend(body);
            }
            Self::Tick { now_ms } => {
                out[4] = 3;
                out.extend(now_ms.to_be_bytes());
            }
        }
        let size = out.len() - 5;
        if size > MAX_PAYLOAD {
            return Err(FrameError::TooLarge(size));
        }
        out[..4].copy_from_slice(&(size as u32).to_be_bytes());
        Ok(out)
    }
}

/// Takes fields off the front of a payload.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], FrameError> {
        let (front, rest) = self.0.split_at_checked(count).ok_or(FrameError::BadPayload("it ends early"))?;
        self.0 = rest;
        Ok(front)
    }

    fn u8(&mut self) -> Result<u8, FrameError> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32, FrameError> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn u64(&mut self) -> Result<u64, FrameError> {
        Ok(u64::from_be_bytes(self.take(8)?.try_into().unwrap()))
    }

    fn text(&mut self) -> Result<String, FrameError> {
        let size = self.u32()? as usize;
        String::from_utf8(self.take(size)?.to_vec()).map_err(|_| FrameError::BadPayload("text that isn't UTF-8"))
    }
}

impl FromCore {
    pub fn decode(kind: u8, payload: &[u8]) -> Result<Self, FrameError> {
        let mut fields = Fields(payload);
        match kind {
            128 => Ok(Self::HttpRequest {
                id: fields.u64()?,
                method: match fields.u8()? {
                    0 => Method::Get,
                    1 => Method::Post,
                    2 => Method::Put,
                    3 => Method::Patch,
                    4 => Method::Delete,
                    _ => return Err(FrameError::BadPayload("unknown method")),
                },
                path: fields.text()?,
                route: fields.text()?,
                body: fields.0.to_vec(),
            }),
            129 => Ok(Self::GatewaySend { op: fields.u8()?, json: fields.0.to_vec() }),
            130 if payload.is_empty() => Ok(Self::Shutdown),
            130 => Err(FrameError::BadPayload("a shutdown carries nothing")),
            _ => Err(FrameError::UnknownKind(kind)),
        }
    }
}

/// Reads one frame, or gives `None` if the stream ended before one began.
pub async fn read(input: &mut (impl AsyncRead + Unpin)) -> anyhow::Result<Option<FromCore>> {
    let mut header = [0; 5];
    if input.read(&mut header[..1]).await? == 0 {
        return Ok(None);
    }
    input.read_exact(&mut header[1..]).await?;
    let size = u32::from_be_bytes(header[..4].try_into().unwrap()) as usize;
    if size > MAX_PAYLOAD {
        return Err(FrameError::TooLarge(size).into());
    }
    let mut payload = vec![0; size];
    input.read_exact(&mut payload).await?;
    Ok(Some(FromCore::decode(header[4], &payload)?))
}

pub async fn write(output: &mut (impl AsyncWrite + Unpin), frame: &ToCore) -> anyhow::Result<()> {
    output.write_all(&frame.encode()?).await?;
    output.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_have_the_documented_bytes() {
        let hello = ToCore::Hello { version: 1 }.encode().unwrap();
        assert_eq!(hello, [0, 0, 0, 2, 0, 0, 1]);
        let event = ToCore::GatewayEvent { sequence: 7, name: b"A".to_vec(), json: b"{}".to_vec() };
        assert_eq!(event.encode().unwrap(), [0, 0, 0, 15, 1, 0, 0, 0, 0, 0, 0, 0, 7, 0, 0, 0, 1, b'A', b'{', b'}']);
    }

    #[test]
    fn requests_decode() {
        let mut payload = vec![0, 0, 0, 0, 0, 0, 0, 9, 1];
        put_bytes(&mut payload, b"channels/1/messages");
        put_bytes(&mut payload, b"POST channels/1/messages");
        payload.extend(b"{}");
        assert_eq!(
            FromCore::decode(128, &payload).unwrap(),
            FromCore::HttpRequest {
                id: 9,
                method: Method::Post,
                path: "channels/1/messages".into(),
                route: "POST channels/1/messages".into(),
                body: b"{}".to_vec(),
            }
        );
        // Every shorter payload that cuts a field is refused, and none panics.
        for end in 0..payload.len() - 2 {
            assert!(FromCore::decode(128, &payload[..end]).is_err(), "{end}");
        }
    }

    #[test]
    fn too_large_is_refused() {
        let event = ToCore::GatewayEvent { sequence: 0, name: vec![], json: vec![0; MAX_PAYLOAD] };
        assert!(matches!(event.encode(), Err(FrameError::TooLarge(_))));
    }

    #[test]
    fn unknown_kinds_are_refused() {
        assert_eq!(FromCore::decode(7, &[]), Err(FrameError::UnknownKind(7)));
    }
}
