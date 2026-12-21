# ADR 0103: media reach the page as blobs

Status: accepted, 2026-12-21

## Context
`<img src>` cannot send the `Authorization` header. We do not use cookies, because cookies are not isolated by port. A token in a media URL would appear in the history and in `Referer`-like places.

## Decision
The interface fetches each media with its session token, and shows it through a `blob:` URL. The CSP allows `blob:` for `img-src` and `media-src` only.

## Consequences
- The server returns one of a short list of raster image, audio and video types after it has checked the first bytes. Everything else is `application/octet-stream` and is only offered as a download.
- A media is fully in memory before it plays. The instance limit (20 MB) makes this acceptable.
- The interface must revoke blob URLs, and it does so when a view goes away and on lock.
