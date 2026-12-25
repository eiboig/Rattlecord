//! A core in plain Rust, which answers `!ping` and stops on `!stop`. It only tests the edge.

use std::io::{Read, Write};

fn field(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend((bytes.len() as u32).to_be_bytes());
    out.extend(bytes);
}

fn send(kind: u8, payload: &[u8]) {
    let mut out = (payload.len() as u32).to_be_bytes().to_vec();
    out.push(kind);
    out.extend(payload);
    let mut stdout = std::io::stdout().lock();
    stdout.write_all(&out).unwrap();
    stdout.flush().unwrap();
}

fn main() {
    assert!(std::env::var_os("DISCORD_TOKEN").is_none(), "the core was given the token");
    let mut input = std::io::stdin().lock();
    let mut header = [0; 5];
    while input.read_exact(&mut header).is_ok() {
        let mut payload = vec![0; u32::from_be_bytes(header[..4].try_into().unwrap()) as usize];
        input.read_exact(&mut payload).unwrap();
        if header[4] != 1 {
            continue;
        }
        let name_end = 12 + u32::from_be_bytes(payload[8..12].try_into().unwrap()) as usize;
        if &payload[12..name_end] != b"MESSAGE_CREATE" {
            continue;
        }
        let json: serde_json::Value = serde_json::from_slice(&payload[name_end..]).unwrap();
        match json["content"].as_str().unwrap() {
            "!ping" => {
                let path = format!("channels/{}/messages", json["channel_id"].as_str().unwrap());
                let mut request = 1u64.to_be_bytes().to_vec();
                request.push(1);
                field(&mut request, path.as_bytes());
                field(&mut request, format!("POST {path}").as_bytes());
                request.extend(br#"{"content":"pong"}"#);
                send(128, &request);
            }
            "!stop" => send(130, &[]),
            _ => {}
        }
    }
}
