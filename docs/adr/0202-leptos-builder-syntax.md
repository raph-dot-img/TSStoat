# ADR 0202: Leptos builder syntax only

Status: accepted, 2026-12-21

## Context
The `view!` macro turns static subtrees into HTML strings and sets `innerHTML`. Trusted Types then block the page (measured, see `docs/research/web.md`).

## Options
1. `view!` and a permissive Trusted Types policy. This removes the protection.
2. `view!` without Trusted Types.
3. The builder syntax, which only uses DOM calls.

## Decision
Option 3. The CSP contains `require-trusted-types-for 'script'` and `trusted-types 'none'`.

## Consequences
- `cargo xtask ui` rejects generated JavaScript that contains an HTML or code injection sink. The rule "no `inner_html`" is thus checked on the result, not only on our source.
- The code is regular Rust, so rustfmt and clippy see all of it.
