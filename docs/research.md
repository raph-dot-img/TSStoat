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
| Fixed 10 s rate window | The window depends on the bucket | The client reads the headers |
| age X25519 identity per file | age 0.13.0 deprecates X25519 and has native post-quantum identities | ADR 0010 |
| An edit replaces the message with a new ciphertext | An edit cannot change attachments | An edit in the long format needs another design, fixed in `PROTOCOL.md` |
| 20 MB per attachment | The limit covers the whole multipart request | A margin is needed |
| Trunk | Trunk writes an inline script | No Trunk (ADR 0201) |

## Toolchain

Rust 1.98.1, clang 18.1.3, cmake 3.28.3, protoc 3.21.12, on Ubuntu 24.04 x86_64. See ADR 0001.

## Not checked online

The release key is identical to its published source (B1). The build environment refuses `stoat.chat`, `api.stoat.chat` and `developers.stoat.chat`. See [BLOCKERS.md](BLOCKERS.md).
