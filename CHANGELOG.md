# Changelog

Each version lists what changes for the user. The numbers follow [Semantic Versioning](https://semver.org).

## Unreleased

- Settings of the Stoat account: username, e-mail, password, two-step verification with a QR code, and recovery codes.
- Correction: after a new installation without a backup, clear text in a conversation that was encrypted before now always waits for your decision. In 1 case out of 127, version 0.1.0 did not ask.

## 0.1.0

First version.

- Encrypted private conversations and groups between TSStoat users, with files, reactions, editions and timed messages.
- Safety numbers, with a comparison by QR code. A new key blocks sending until the user decides.
- Several devices for one account, and encrypted, signed backups.
- Clear conversations, groups and servers of Stoat, with administration, moderation and reports.
- Local vault with a passphrase, and automatic lock.
- Interface in French and in English, light and dark.
- `verify-release`, `update check` and `doctor` in the terminal.

Known limits: no voice or video call, no encryption in server channels, no change of the password or of the second factor of the Stoat account, and no external audit.
