# TSStoat

**Truly Safe Stoat**

TSStoat is a client for [Stoat](https://stoat.chat) (formerly Revolt). It adds end-to-end encryption.

> Unofficial client, not affiliated with Stoat or Signal.
> This software has had no external audit. Do not trust it with your safety if your life or your freedom depends on it.

## State

Version 0.1.0 is the first version. The automatic tests use a simulated Stoat server. With the real one, there is only one manual test: an encrypted private conversation between Windows and Linux. [PROGRESS.md](PROGRESS.md) says what works, with the evidence.

## How it works

TSStoat is one program.

1. You start the program.
2. It opens its interface in your browser. This page comes from your computer, not from a web site.
3. The program does all the work: network, encryption, storage. The browser never receives your keys or your Stoat token.

The encryption uses three known tools. TSStoat invents no cryptography.

- **libsignal** encrypts the messages.
- **age** encrypts the files, the local vault and the backups.
- **minisign** signs the identities, the backups and the versions of the program.

## What TSStoat does not protect

- Stoat always sees who speaks to whom, when, the approximate size and the members of groups.
- Server channels are not encrypted.
- A conversation is encrypted only if both people use TSStoat and accept.
- At first contact, a malicious instance can sit between you. Compare your safety number by another channel.
- Stoat sees your IP address, unless you send the traffic through Tor. Tor does not hide your account.
- A compromised computer or a malicious browser extension can read everything.

The [threat model](docs/THREAT_MODEL.md) gives the complete list.

## Build the program

You need Rust (the version in `rust-toolchain.toml` installs itself), clang, libclang, cmake, protoc, libsodium and Go.

```sh
cargo xtask ui --release
cargo build --release -p tsstoat
./target/release/tsstoat
```

## Check the code

```sh
cargo xtask tools    # once
cargo xtask verify   # every check
```

The tests use a simulated Stoat server. They never contact the real one.

## Documents

- [User guide](docs/USER_GUIDE.md)
- [Threat model](docs/THREAT_MODEL.md)
- [Protocol](docs/PROTOCOL.md)
- [Local storage](docs/STORAGE.md)
- [Coverage of the Stoat API](docs/API_COVERAGE.md)
- [Architecture decisions](docs/adr/README.md)

## Licence

[AGPL-3.0-only](LICENSE). The tests contain [axe-core](crates/tss-web/tests/vendor/axe/README.md), under the MPL-2.0 licence. The program does not contain it.
