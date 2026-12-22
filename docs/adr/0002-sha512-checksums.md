# ADR 0002: SHA-512 for the checksums of a release

Status: accepted, 2026-12-22. Decided by the maintainer.

## Decision
- The signed list of a release is `SHA512SUMS`, and its signature is `SHA512SUMS.minisig2`. They replace `SHA256SUMS`, which SPEC.md asked for at first. Section 11 of SPEC.md is changed.
- `verify-release` and `update check` accept only SHA-512. No release was published with the old list, so there is no compatibility to keep.
- The old fixtures stay. A test uses them to check that a SHA-256 list is refused.

## Limits
- The encrypted files, the fingerprints of the protocol and the local store keep SHA-256. A change there would change the protocol, and it is not a checksum of a download.
- GitHub computes its own SHA-256 for the provenance attestation. `gh attestation verify` expects it by default.
