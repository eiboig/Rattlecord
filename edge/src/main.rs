use std::{env, time::Duration};

use anyhow::{Context, Result};
use rattlecord_edge::{DISCORD_REST, Settings, run};
use twilight_gateway::Intents;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let core = env::args_os().nth(1).context("usage: rattlecord-edge CORE")?;
    let token = env::var("DISCORD_TOKEN").context("set DISCORD_TOKEN")?;
    let intents = match env::var("DISCORD_INTENTS") {
        Ok(bits) => Intents::from_bits_truncate(bits.parse().context("DISCORD_INTENTS isn't a number")?),
        // Enough for slash commands, and none that Discord has to be asked for.
        Err(_) => Intents::GUILDS,
    };
    run(Settings {
        core: core.into(),
        token,
        intents,
        tick: Duration::from_millis(100),
        rest: env::var("DISCORD_REST").unwrap_or_else(|_| DISCORD_REST.into()),
        gateway_proxy: env::var("DISCORD_GATEWAY_PROXY").ok(),
    })
    .await
}
