# Architecture

TSStoat is one program. It talks to a Stoat instance, encrypts, stores, and serves its own interface to the browser of the same machine. This document gives the map. `SPEC.md` is the authority, and `docs/adr/` explains each choice.

## The parts

| Crate | Role | Uses |
|---|---|---|
| `tsstoat` | Program: command line, launch and stop, updates, assembly | all the crates below, except `tss-ui` and `tss-mock` |
| `tss-core` | Business logic: states of the conversations, outbox, synchronisation, orders of the user | `tss-crypto`, `tss-stoat`, `tss-store`, `tss-wire`, `tss-ipc` |
| `tss-crypto` | libsignal, age and minisign. No network, no disk | `tss-wire` |
| `tss-wire` | Formats of the encrypted messages, with strict and bounded reading | |
| `tss-store` | Vault and encrypted database | `tss-crypto` |
| `tss-stoat` | REST, WebSocket and file client of an instance | |
| `tss-web` | HTTP server on `127.0.0.1`, with the interface inside | `tss-ipc` |
| `tss-ui` | Interface in Rust, compiled to WebAssembly | `tss-ipc` |
| `tss-ipc` | Commands, replies and events between the page and the program | |
| `tss-mock` | Simulated Stoat server, for tests only | |
| `xtask` | Build, checks and release files | |

Three rules keep the parts apart:

- Only `tss-crypto` depends on libsignal, age and minisign. `cargo xtask scan` checks it.
- `tss-crypto` does not know Stoat, and `tss-stoat` does not know the cryptography. `tss-core` joins them.
- `tss-ipc` has no type for a private key, a session state or the Stoat token. So the page cannot receive one (I2).

```text
browser page (tss-ui)
      │  commands, replies, events (tss-ipc), on 127.0.0.1
tss-web ── Backend trait ── tsstoat
      │
tss-core ──┬── tss-crypto ── tss-wire
           ├── tss-store
           └── tss-stoat ── HTTPS and WebSocket ── Stoat instance
```

## An encrypted message leaves

1. The user clicks. The page sends the text and the privacy state that it shows.
2. `tss-core` compares this state with the real one. If they differ, nothing leaves (I3, I4).
3. The engine of `tss-crypto` encrypts. It returns the bytes and the records that changed, and it saves nothing itself.
4. One transaction of `tss-store` writes the new keys, the readable copy and the item of the outbox. Only then does the engine accept its new state (I8).
5. The outbox sends the bytes. Each new try sends the same bytes. After a lost answer, it looks in the history before it sends again.

Clear and encrypted messages have two different types. Only the state of the conversation can make a clear one (`tss_core::conversation`, ADR 0021).

## An encrypted message arrives

1. `tss-stoat` checks the size, the identifiers and the type of the event. The instance is hostile (I6).
2. `tss-core` reads the messages of a conversation in their order, and asks for the missing ones after a cut.
3. The engine decrypts. `tss-core` compares the instance, the channel and the author inside with those outside.
4. The new keys and the readable copy go into one transaction. The page then receives an event.

## Threads

- Network and local server: `tokio`.
- The engine has its own thread, because a signature takes up to one second.
- The database blocks, so it runs outside the asynchronous threads.
- The state of the account is behind one lock, which is never held during a network call.

## The interface

- The page has a session token of its own. It is not the Stoat token. `docs/THREAT_MODEL.md`, section 3, explains the launch.
- A reply answers a command. An event carries the whole new value of an object, so that the same event twice changes nothing.
- The page shows only the functions that the program announces.

## More

- Formats and states of the encryption: `docs/PROTOCOL.md`.
- Files on the disk: `docs/STORAGE.md`.
- Attacks and limits: `docs/THREAT_MODEL.md`. Proofs: `docs/INVARIANTS.md`.
- Functions of Stoat: `docs/API_COVERAGE.md`.
