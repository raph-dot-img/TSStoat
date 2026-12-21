# Phase 0 research: local web interface

Checked on 2026-12-21. "Measured" means that we ran it in this environment (Linux x86_64, Chromium 1243 build from Playwright). "Read" means that we read the source or the page.

## Versions

| Item | Version | Source |
|---|---|---|
| Leptos | 0.8.23 (stable). 0.9.0-rc2 exists, not used | crates.io index |
| tachys / leptos_macro | 0.2.19 / 0.8.20 | pulled by Leptos 0.8.23 |
| wasm-bindgen, wasm-bindgen-cli-support | 0.2.130 | crates.io index |
| Trunk | 0.22.3, evaluated and not used | crates.io index |
| axum | 0.8.9 | crates.io index |
| pulldown-cmark | 0.13.6 | crates.io index |

## Trunk and a strict CSP

- Trunk writes an inline module script in `index.html` (read: `src/pipelines/rust/initializer.js`, `src/pipelines/html.rs`).
- Trunk can add a nonce placeholder (`create_nonce`, `nonce_placeholder`), but the server must then replace it on each response. `script-src` would need a nonce in addition to `'self'`.
- Trunk is also an external tool that the developer must install at the right version, and it can download `wasm-bindgen` by itself.
- **Decision**: no Trunk. `cargo xtask ui` calls Cargo, then the library `wasm-bindgen-cli-support`, locked by `Cargo.lock`. The bootstrap script is a static file. See ADR 0101.
- Measured: a Leptos page built this way loads with `script-src 'self' 'wasm-unsafe-eval'` and nothing else.

## Trusted Types

- Baseline "newly available" since 2026-02-24: Chrome and Edge 83, Safari 26, Firefox 148 ([web-features](https://web-platform-dx.github.io/web-features-explorer/features/trusted-types)). Older browsers ignore the directives, so this is a second layer, not the only one.
- **The Leptos `view!` macro is not compatible.** For a static subtree, `leptos_macro` emits `InertElement`, and `tachys` sets `innerHTML` on a `<template>` (read: `leptos_macro/src/view/mod.rs`, `is_inert_element`; `tachys/src/renderer/dom.rs`, `create_element_from_html`). Measured: with `require-trusted-types-for 'script'`, the page stays empty with "This document requires 'TrustedHTML' assignment".
- **The Leptos builder syntax is compatible** (`section().class(..).child(..)`). It creates each node with DOM calls. Measured: the same page works with `trusted-types 'none'`, and the generated JavaScript no longer contains `innerHTML` at all. The optimised prototype is also smaller: 219 KB instead of 494 KB of WebAssembly (the `view!` version was a cdylib, the builder version a bin; same profile).
- **Decision**: builder syntax only, `trusted-types 'none'`, and a build step that fails if the generated JavaScript contains `innerHTML`, `outerHTML`, `insertAdjacentHTML`, `document.write`, `eval(` or `new Function`. See ADR 0102.

## `forbid(unsafe_code)` and WebAssembly

- `#[wasm_bindgen]` is not needed: a `bin` target with a plain `main` is started by the generated glue. Measured: Leptos 0.8.23 compiles in a crate that forbids `unsafe_code`.

## Styles

- `style-src 'self'` blocks `style="..."` attributes in HTML. It does not block the CSSOM. Leptos `.style((name, value))` uses `setProperty`. Measured: it works.

## Files in the binary

- `rust-embed` and `include_dir` were considered. A small `build.rs` with `include_bytes!` gives the same result without a dependency, and it lets a release build fail if the interface was not built.

## Access to `127.0.0.1` from a web site

- Chrome asks the user for a permission before a public site reaches a loopback address, for `fetch` and WebSocket ([Local Network Access](https://developer.chrome.com/docs/modern-web-guidance/guides/security/local-network-access)). Other browsers differ. We do not rely on it: exact `Host`, exact `Origin` and the session token are the protection.
- A page on `127.0.0.1` that calls `127.0.0.1` is not concerned.

## Launch file

- The launch file uses `<meta http-equiv="refresh">`, so it needs no script.
- Known risk, not measured here: a browser packaged with Snap or Flatpak can be unable to read a file in a hidden directory or in `/tmp`. The program therefore also offers `--no-open`, which prints the one-time address in the terminal.

## Browser tests

- `wasm-bindgen-test` tests units in a browser, but it does not test our server headers.
- `chromiumoxide` 0.9.1 and `fantoccini` 0.22.2 exist. The first compiles the whole DevTools protocol; the second needs a matching chromedriver.
- **Decision**: tests start the real server and drive an installed Chromium through a small DevTools client on `tokio-tungstenite`. No npm. Set `TSS_CHROMIUM` to choose the binary.
