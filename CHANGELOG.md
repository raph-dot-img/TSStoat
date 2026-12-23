# Changelog

Each version lists what changes for the user. The numbers follow [Semantic Versioning](https://semver.org).

## Unreleased

- All the traffic can go through Tor or another SOCKS5 proxy, from the first connection. If the proxy stops, TSStoat stays offline: it never connects directly instead. Version 0.1.0 ignores this setting: sign out before you go back to it, or it connects directly.
- A warning shows before a link opens in the browser, outside of the proxy.
- `update check` accepts `--tor`, `--proxy=<address>` and `--direct`. Without an option, it now asks before it contacts GitHub directly.
- Settings of the Stoat account: username, e-mail, password, two-step verification with a QR code, and recovery codes.
- New look: floating panels, message bubbles, and a glass effect that a setting turns off. TSStoat also turns it off when the system asks for less transparency.
- The panel "Who can read?" tells who can read the next message. It holds the safety number, the timed messages and the order to enable encryption. In a narrow window, the badge at the top of the conversation opens it.
- The friends are next to the name of the program, at the top left.
- The main button stays readable under the mouse.
- Correction: after a new installation without a backup, clear text in a conversation that was encrypted before now always waits for your decision. In 1 case out of 127, version 0.1.0 did not ask.

Going back: version 0.1.0 opens the vault of this version and keeps its settings, except the glass. It restores a backup of this version without the settings.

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
