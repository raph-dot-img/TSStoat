# ADR 0100: an in-house Stoat client

Status: accepted, 2026-12-21.

## Decision

`tss-stoat` is written in-house. No community library is used. `docs/research/stoat.md`, section 6, has the comparison.

- **Tolerant types.** Every enumeration that comes from the server has an unknown case. A new server value never makes a whole response fail.
- **Tests against the frozen OpenAPI.** One test compares each route of the client with the spec. The simulated server checks each request and each response against the same spec, so a wrong assumption of the client cannot hide in the mock.
- **TLS: rustls with `aws-lc-rs`, and the certificate store of the system.** `aws-lc-rs` offers the hybrid key exchange X25519MLKEM768, which matters for an observer that stores traffic. It prefixes its symbols, so it does not clash with the BoringSSL of libsignal. The system store lets a self-hosted instance use a private authority.
- **No proxy from the environment.** `HTTP_PROXY` and similar variables are ignored: the binary contacts only the chosen instance (I10). The user can choose a proxy in the interface (ADR 0101).
- **No redirect on API calls.** The session token would follow it.
- **HTTPS only.** Plain HTTP needs the cargo feature `insecure-loopback` and a loopback host. Release builds do not enable it.
- **`HumanAction` argument on each write (I9).** Every function that publishes something on Stoat takes a `&HumanAction`. Only the code that handles a click may create one, so a review can list every place that does.
- **No automatic retry of a write after an ambiguous failure.** The error says `Delivery::Unknown`. The outbox of `tss-core` then looks for its nonce in the history. A 429 is retried, because the server refuses the call before it runs it.
