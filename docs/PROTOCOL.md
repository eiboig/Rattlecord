# The pipe between the edge and the core

The edge starts the core and talks to it over the core's standard input and output. The core's logs go to standard error. Neither side assumes what language the other is written in.

## Frames

All integers are unsigned and big-endian.

| Field | Size | Meaning |
|---|---|---|
| length | 4 bytes | The payload's size, without this header |
| kind | 1 byte | Which message it is |
| payload | `length` bytes | The message |

A payload is at most 16 MiB (16,777,216 bytes). A receiver stops the run at a larger length, since it can no longer trust the stream. Below, `bytes32` is a 4-byte length and that many bytes, and `rest` is all that is left of the payload.

## From the edge to the core

| Kind | Message | Payload |
|---|---|---|
| 0 | `Hello` | version `u16`. It is always the first frame, and this document is version 1. |
| 1 | `GatewayEvent` | sequence `u64`, name `bytes32`, the event's `d` as JSON `rest` |
| 2 | `HttpResult` | request id `u64`, status `u16`, flags `u8`, limit `u32`, remaining `u32`, reset after `u64`, retry after `u64`, bucket `bytes32`, body `rest` |
| 3 | `Tick` | Unix time in milliseconds `u64` |

A status of 0 means that no answer came, and then the body says why. The flags say which of the headers were there, from the lowest bit: limit, remaining, reset after and retry after. The fifth bit is set if the limit is global. A missing number is 0. Times are in milliseconds, rounded up.

The edge sends a `Tick` at least every 100 milliseconds, and one right before each `GatewayEvent` and `HttpResult`. So a core's time is never old when it takes one of these in.

The edge copies an event's JSON byte for byte, and it sends events that it doesn't know. So a core has to skip names that it doesn't know.

## From the core to the edge

| Kind | Message | Payload |
|---|---|---|
| 128 | `HttpRequest` | request id `u64`, method `u8`, path `bytes32`, route `bytes32`, JSON body `rest` |
| 129 | `GatewaySend` | opcode `u8`, the message's `d` as JSON `rest` |
| 130 | `Shutdown` | nothing |

The methods are GET 0, POST 1, PUT 2, PATCH 3 and DELETE 4. A path has no leading slash and is relative to `https://discord.com/api/v10/`. The route names the request's rate limit group, and the edge only logs it. The edge sends each request at once and gives one `HttpResult` for it, so the core must do all rate limiting itself.

The edge adds the bot's token to each request, and never gives it to the core.
