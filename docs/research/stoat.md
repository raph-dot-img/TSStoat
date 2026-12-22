# Research: Stoat (phase 0)

Date: 21 December 2026.

Sources read:

| Source | Version or commit |
|---|---|
| Production: `https://api.stoat.chat/` and `https://stoat.chat/api/openapi.json` | 0.16.6, read on 21 December 2026. Read again on 22 December 2026, before version 0.1.0: no change |
| Server `stoatchat/stoatchat`, tag `v0.16.6` | `f54341ae4d5b9b4414543a2cbdd55f26b4a26ffe` (11 December 2026) |
| Server, development branch | `442669ac82d2e661c1c19611c4441575836be29b` (18 December 2026) |
| Policy and terms, `stoat.chat` | versions of 11 February 2025 and 30 June 2026 |
| Documentation: `docs/` of the server repository | same commit as the server |
| Official client `stoatchat/for-web` | `8470299be770289ac9ebb59be2bf7536c6992ae8` |
| SDK `stoatchat/javascript-client-sdk` | `869f60b5e3daf484e7bd4266f401f63bb761c54d` |

The quoted paths are relative to the server repository. The code of `v0.16.6` is authoritative. The development branch is ahead of production, even though it shows the number 0.16.0.

## 1. Confirmed online

- **`GET https://api.stoat.chat/`** announces version 0.16.6. Files: `https://cdn.stoatusercontent.com`. Proxy: `https://proxy.stoatusercontent.com`. Events: `wss://events.stoat.chat`. Captcha and e-mail verification: active.
- **Limits in service**: 2,000 for a message, 5 attachments, 100 members per group, 20,000,000 bytes per request. An account less than 72 h old has 50 servers and 5 friend requests. The others have 100 servers and 10 requests.
- **OpenAPI**: 131 API endpoints. `docs/vendor/stoat/openapi.json` is the exact copy of this file.
- **Automated activity (basis of I9)**, community policy: "Automated activity from user accounts that is performed without explicit, manual initiation by the account holder is forbidden." The policy also forbids the automatic collection of messages, members and profiles without permission.
- **Terms of use**: a keyword search found no clause about third-party clients or about encryption. This is not legal advice.

The development branch adds endpoints that do not exist in production: notification settings per channel and per server, `GET /users/@me/entitlements`, official system account, configurable rates. TSStoat does not use them.

**Notifications.** In production, the official client keeps these settings in the synchronised settings, key `notifications`: `{server, channel, server_mutes, channel_mutes}`. A value is `all`, `mention` or `none`. A mute is `{until?: milliseconds}` (`for-web`, `NotificationOptions.ts`). TSStoat reaches them with `fetch_settings` and `set_settings`.

## 2. Facts of section 3, checked

| Fact of the spec | Result | Source |
|---|---|---|
| API `https://api.stoat.chat`, events `wss://events.stoat.chat` | Confirmed by the documentation | `docs/docs/developers/endpoints.md` |
| `GET /` gives the configuration | Confirmed. `features.autumn.url`: files. `features.january.url`: proxy. `ws`: events. `features.limits`: limits | `crates/delta/src/routes/root.rs` |
| `X-Session-Token` header, MFA possible | Confirmed | `docs/docs/developers/api/authentication.md`, `routes/session/login.rs` |
| WebSocket `version=1`, `json` or `msgpack` | Confirmed | `crates/bonfire/src/config.rs` |
| Token in the `Authenticate` frame | Confirmed. The official SDK puts the token in the URL. TSStoat does not | `crates/bonfire/src/websocket.rs` |
| Ping every 10 to 30 s | Confirmed by the documentation. The official SDK uses 30 s and waits 10 s for the Pong | `events/establishing.md`, SDK `EventClient.ts` |
| 2,000 characters per message | **Inaccurate: 2,000 UTF-8 bytes.** The server uses `len()`. The descriptions of embeds count too | `Message::validate_sum` |
| 5 attachments, 20 MB, 100 members | Confirmed: default values, 20,000,000 bytes | `crates/core/config/Revolt.toml` |
| Rate limit window of 10 s | Confirmed in 0.16.6. The development branch makes the window configurable. The client reads the window in the headers, so it accepts both | `crates/core/ratelimits/src/ratelimiter.rs` |
| 429 with `retry_after` in milliseconds | Confirmed, with one exception: `InSlowmode.retry_after` is in seconds | `ratelimits/src/rocket.rs`, `message_send.rs` |
| No E2EE, no key server | Confirmed: no route of this kind in the OpenAPI | `docs/vendor/stoat/openapi.json` |
| A custom client must warn of the risks | Confirmed: "In regards to custom clients, provide a warning of any potential risks or clear it with us" | `docs/docs/faq.md` |

## 3. Differences between the documentation and the code

- **`Error` frame of the WebSocket.** The documentation shows `{"type":"Error","error":"…"}`. The code sends `{"type":"Error","data":{"type":"InvalidSession"}}`. TSStoat accepts both.
- **`ready=user_settings[key]`.** The code compares the whole text with `user_settings`. So the form with a key is never recognised. TSStoat uses `POST /sync/settings/fetch`.
- **`user_settings` in `Ready`** is an object `{key: [timestamp, text]}`, not an array.
- **`UserRelationship`** does not contain `status`. The state is in `user.relationship`.
- **Undocumented events**: `BulkMessageDelete`, `ServerRoleRanksUpdate`, `UserSettingsUpdate`, `UserSlowmodes`, `Webhook*`, `Voice*`, `ReportCreate`.
- **`channel_unreads`** arrives in `Ready` only on request. As soon as one `ready` parameter exists, all the fields that are not named disappear.

## 4. Default rates

Source: `crates/delta/src/util/ratelimits.rs` in 0.16.6. Each window lasts 10 s. These values will change with the next version: for example, sending messages will go to 7 calls in 7 s.

| Bucket | Calls |
|---|---|
| `users` | 20 |
| `users` in PATCH, per target | 2 |
| `users/<id>/default_avatar` | 255 |
| `POST` of `channels/<id>/messages` | 10 |
| `channels/<id>` | 15 |
| `servers/<id>`, moderation included | 5 |
| `auth` | 15 |
| `auth` in DELETE | 255 |
| `safety/report` | 3 |
| other | 20 |
| file upload (Autumn) | 10 |

A call refused by the limit is never executed. So a new attempt is safe.

## 5. Facts that change the design

1. **An edit cannot change the attachments.** `DataEditMessage` contains only `content` and `embeds`. An encrypted edit in the long format cannot replace the original message.
2. **The nonce is not enough against duplicates.** The server keeps the last 1,000 nonces in the memory of one process. A duplicate returns `InvalidOperation` (400). The nonce is saved with the message: after a disconnection, read the history again and look for the nonce.
3. **An attachment is used only once.** It must come from the same account. A file that is not attached answers 404.
4. **A file is public for anyone who knows its URL.** Autumn asks for no token for reading.
5. **Autumn re-encodes images** in JPEG, PNG, AVIF and TIFF to remove the EXIF data. An age file is not recognised as an image. It stays intact.
6. **`body_limit_size` is 20,000,000 bytes** and covers the whole multipart request. So a file of exactly 20,000,000 bytes fails. A margin is necessary.
7. **`GET /users/{id}/dm` creates the channel** if it does not exist. It is a write in the sense of I9.
8. **A private message requires a friendship.** Otherwise, the channel is read-only (`calculate_user_permissions`).
9. **Revoking a session requires an MFA ticket** (`X-MFA-Ticket`), even without active MFA. The password is then the proof.
10. **Deleting a server requires no ticket** in 0.16.6. The next version will ask the owner for one, if MFA is active.
11. **Login**: an account without MFA receives `Success`. With MFA, it receives `MFA` and a ticket. After 3 wrong TOTP codes, the ticket is deleted.
12. **Invitations can contain a code** that is the ID of the server, for a public server.
13. **The length limit depends on the age of the account** (`new_user` during `new_user_hours`, then `default`). TSStoat takes the limit of the account, calculated with the date of its ULID.
14. **A `clear` field** comes with the update events. The server applies `data`, then erases the fields of `clear`. TSStoat keeps this order.
15. **A new account (less than 12 h)** cannot mention on a public server.
16. **The OpenAPI spec is wrong about `GET /servers/{id}?include_channels=true`.** It announces a list of IDs. The code sends `Channel` objects (`models/src/v0/servers.rs`). The `channels` field is even written twice in the JSON: the IDs, then the objects. The client keeps the last one. The simulated server corrects the spec on this point only.
17. **`GET /` contains `stoat` and `revolt`**, with the same version. The client reads both names.

## 6. Community Rust libraries

Criterion of the spec: maintained, user account, dependency audit.

| Library | Version, date | User account | Verdict |
|---|---|---|---|
| [`stoat-rs`](https://github.com/zomatree/rust-stoat-sdk) | 0.2.5, last commit on 20 July 2026 | Yes, through `X-Session-Token`; no login and no MFA | Refused. `native-tls` pulls in OpenSSL on Linux. Depends on `revolt-database` and, by default, on LiveKit |
| [`kaho`](https://github.com/reinacchi/kaho) | 0.0.5, 26 September 2026 | MFA endpoints are named | Refused. Version 0.0.x, a single author, no bound on the answers |
| [`mutiny-rs`](https://github.com/arsabutispik/mutiny-rs) | 0.5.1, 12 December 2025 | No: `x-bot-token` only | Refused. `native-tls`, inactive for a year |
| `rive`, `revolt-rs`, `ruvolt`, `ataraxia`, `revolt_api`, `reywen` | 2022 to 2024 (`rive-http`: February 2026) | Variable | Refused. Old Revolt API |
| [`revolt-models`](https://github.com/stoatchat/stoatchat) (official) | 0.16.6, 11 December 2026, MIT | Types only | Refused. Closed enumerations: a new value from the server would make parsing fail. Pulls in `revolt-config` |

Decision: in-house client, with types that tolerate unknown values. Tests compare these types and each route with the frozen spec. See `docs/adr/0100-stoat-client.md`.
