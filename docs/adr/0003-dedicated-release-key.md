# ADR 0003: a release key for TSStoat only

Status: accepted, 2026-12-22. Decided by the maintainer.

## Decision
- The key `762B919321B25F50` (SLH-DSA-SHA2-128s) signs the releases of TSStoat, and nothing else. It replaces the personal key of the maintainer, `CEFAA62E8FF79B21`. Section 11 of SPEC.md is changed.
- If this key leaks, the other software of the maintainer is not affected.
- The trusted comment stays mandatory. It names the product and the version, so the signature of an old version cannot pass for a new one.

## Limits
- No release was signed with the old key, so there is no transition. The test builds of 0.1.0 made before this change contain the old key: they will refuse the first release, and must be replaced by hand.
