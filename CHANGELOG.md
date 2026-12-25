# Changelog

## 0.1.0 (not released yet)

The first version, for x86-64 Linux.

- An edge in Rust that holds the connection to Discord, and a core in Rattle that decides.
- `client`: events in, requests out, within Discord's rate limits. It sends a request again after a 429.
- `slash`: declares slash commands, reads their options and makes answers.
- `events`: `READY`, `GUILD_CREATE`, `MESSAGE_CREATE` and `INTERACTION_CREATE` as types. Others come as JSON.
- `json`, `permissions`, `ratelimit`, `snowflake` and `frame`, each proved to do what its specification says.
- Two example bots, and a container image.
- Version 1 of the pipe's format.
