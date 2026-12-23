# ADR 0206: glass interface

Status: accepted, 2026-12-23

## Decision
- The bars and the windows are translucent. The messages stay on an opaque sheet, and the badges are always opaque: a security state is not a decoration.
- There are two sorts of glass. The panels that stay over the drawing use a copy of the drawing that is already blurred (`river-*-soft.svg`). Only what floats over messages uses `backdrop-filter`: the two bars of a conversation, the dialogs, and the panels of a small screen.
- The opacity comes from the contrast, not from the taste. A unit test of `tss-ui` computes each text on its worst background: any colour of the drawing for the panels, black and white for the bars. The minimum is 4.5.
- The setting `glass` is on by default. The style sheet also turns the glass off for `prefers-reduced-transparency`, for forced colours, and for a browser that cannot blur.
- The bars float over the list of messages. A `ResizeObserver` gives their height to the style sheet, so that the list keeps a free space at each end.
- In a low window or at a large zoom (`max-height: 35rem`), nothing floats: the whole sheet scrolls, and the header stays in view because it has the encryption state (I4).
- No style in the page: the CSP stays the same.

## Why
Measured on 23 December 2026, with Chromium 1920x1080, without a graphics card, during a continuous scroll. With `backdrop-filter` on every panel, a picture took 29 ms on average (50 ms at worst). With the blurred copy, it takes 17 ms, the same as without glass. The fixed panels were the cost: the browser computed their blur again at each picture.

## Limits
- The glass does not bend the image as on Apple systems. This needs a filter that only Chromium supports.
- The speed was not measured in Firefox or Safari.
- Version 0.1.0 refuses unknown settings, and then does not open the vault. The setting `glass` is thus in its own record, and the record of the settings keeps the format of 0.1.0. A backup holds both together, so 0.1.0 restores it without the settings.
