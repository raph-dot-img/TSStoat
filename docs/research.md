# Phase 0 research

Checked on 2026-12-21. Each part has its own file, with links, versions and commits:

- [Cryptography: libsignal, age, minisign](research/crypto.md), with the prototype output
- [Stoat: API, limits, server behaviour, community libraries](research/stoat.md) (in French)
- [Local interface: Leptos, CSP, Trusted Types](research/web.md)
- [API coverage matrix](API_COVERAGE.md)

## Where the facts differ from SPEC.md section 3

| SPEC.md | Fact | Effect |
|---|---|---|
| 2,000 characters per message | 2,000 **UTF-8 bytes** | Size checks count bytes |
| age X25519 identity per file | age 0.13.0 deprecates X25519 and has native post-quantum identities | ADR 0010 |
| An edit replaces the message with a new ciphertext | An edit cannot change attachments | An edit in the long format needs another design, fixed in `PROTOCOL.md` |
| 20 MB per attachment | The limit covers the whole multipart request | A margin is needed |
| Trunk | Trunk writes an inline script | No Trunk (ADR 0201) |

## Toolchain

Rust 1.98.1, clang 18.1.3, cmake 3.28.3, protoc 3.21.12, on Ubuntu 24.04 x86_64. See ADR 0001.

## Checked online

Production runs Stoat 0.16.6. The OpenAPI copy, the limits, the terms (basis of I9) and the release key were compared with their online sources. See [BLOCKERS.md](BLOCKERS.md), B1 and B2.
