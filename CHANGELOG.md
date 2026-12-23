# Changelog

Each version lists what changes for the user. The numbers follow [Semantic Versioning](https://semver.org).

## Unreleased

- All the traffic can go through Tor or another SOCKS5 proxy, from the first connection. If the proxy stops, TSStoat stays offline: it never connects directly instead. Version 0.1.0 ignores this setting: sign out before you go back to it, or it connects directly.
- A warning shows before a link opens in the browser, outside of the proxy.
- `update check` accepts `--tor`, `--proxy=<address>` and `--direct`. Without an option, it now asks before it contacts GitHub directly.
- Settings of the Stoat account: username, e-mail, password, two-step verification with a QR code, and recovery codes.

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
