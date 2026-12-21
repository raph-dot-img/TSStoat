# ADR 0101: build the interface without Trunk

Status: accepted, 2026-12-21

## Context
SPEC section 9 asks for a CSP without `'unsafe-inline'`. Trunk 0.22.3 writes an inline script. A nonce or a hash would work around it, and Trunk stays an external tool to install.

## Decision
`cargo xtask ui` compiles `tss-ui` for `wasm32-unknown-unknown`, then calls the library `wasm-bindgen-cli-support`. The bootstrap script, the style sheet and the page are static files in `crates/tss-ui/static`. `crates/tss-web/build.rs` embeds the result.

## Consequences
- `Cargo.lock` pins the whole chain. The versions of `wasm-bindgen` and `wasm-bindgen-cli-support` must be equal, or the build fails.
- No automatic reload during development.
- A release build of `tss-web` fails if the interface was not built first. A debug build works and says so in the page.
