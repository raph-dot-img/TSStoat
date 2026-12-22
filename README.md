# TSStoat

**Truly Safe Stoat** · [Français](#français) · [English](#english)

## Français

TSStoat est un client pour [Stoat](https://stoat.chat) (ex-Revolt). Il ajoute le chiffrement de bout en bout.

> Client non officiel, sans lien avec Stoat ni avec Signal.
> Ce logiciel n'a pas eu d'audit externe. Ne lui confie pas ta sécurité si ta vie ou ta liberté en dépend.

### État

La version 0.1.0 est écrite, mais pas publiée. Les tests automatiques utilisent un serveur Stoat simulé. Avec le vrai, un seul essai manuel existe : une conversation privée chiffrée entre Windows et Linux. [PROGRESS.md](PROGRESS.md) dit ce qui marche, avec les preuves.

### Comment ça marche

TSStoat est un seul programme.

1. Tu lances le programme.
2. Il ouvre son interface dans ton navigateur. Cette page vient de ton ordinateur, pas d'un site web.
3. Le programme fait tout le travail : réseau, chiffrement, stockage. Le navigateur ne reçoit jamais tes clés ni ton jeton Stoat.

Le chiffrement utilise trois outils connus. TSStoat n'invente aucune cryptographie.

- **libsignal** chiffre les messages.
- **age** chiffre les fichiers, le coffre local et les sauvegardes.
- **minisign** signe les identités, les sauvegardes et les versions du programme.

### Ce que TSStoat ne protège pas

- Stoat voit toujours qui parle à qui, quand, la taille approchée et les membres des groupes.
- Les salons de serveur ne sont pas chiffrés.
- Une conversation est chiffrée seulement si les deux personnes utilisent TSStoat et l'acceptent.
- Au premier contact, une instance malveillante peut se placer entre vous. Comparez votre numéro de sécurité par un autre moyen.
- Un ordinateur compromis ou une extension de navigateur malveillante peuvent tout lire.

Le [modèle de menace](docs/THREAT_MODEL.md) donne la liste complète, en anglais.

### Construire le programme

Il te faut Rust (la version de `rust-toolchain.toml` s'installe seule), clang, libclang, cmake, protoc, libsodium et Go.

```sh
cargo xtask ui --release
cargo build --release -p tsstoat
./target/release/tsstoat
```

### Contrôler le code

```sh
cargo xtask tools    # une fois
cargo xtask verify   # tous les contrôles
```

Les tests utilisent un serveur Stoat simulé. Ils ne contactent jamais le vrai.

### Documents

- [Guide utilisateur](docs/USER_GUIDE.md)
- [Modèle de menace](docs/THREAT_MODEL.md)
- [Protocole](docs/PROTOCOL.md)
- [Stockage local](docs/STORAGE.md)
- [Couverture de l'API de Stoat](docs/API_COVERAGE.md)
- [Décisions d'architecture](docs/adr/README.md)

### Licence

[AGPL-3.0-only](LICENSE). Les tests contiennent [axe-core](crates/tss-web/tests/vendor/axe/README.md), sous licence MPL-2.0. Le programme ne le contient pas.

## English

TSStoat is a client for [Stoat](https://stoat.chat) (formerly Revolt). It adds end-to-end encryption.

> Unofficial client, not affiliated with Stoat or Signal.
> This software has had no external audit. Do not trust it with your safety if your life or your freedom depends on it.

### State

Version 0.1.0 is written, but not published. The automatic tests use a simulated Stoat server. With the real one, there is only one manual test: an encrypted private conversation between Windows and Linux. [PROGRESS.md](PROGRESS.md) says what works, with the evidence.

### How it works

TSStoat is one program.

1. You start the program.
2. It opens its interface in your browser. This page comes from your computer, not from a web site.
3. The program does all the work: network, encryption, storage. The browser never receives your keys or your Stoat token.

The encryption uses three known tools. TSStoat invents no cryptography.

- **libsignal** encrypts the messages.
- **age** encrypts the files, the local vault and the backups.
- **minisign** signs the identities, the backups and the versions of the program.

### What TSStoat does not protect

- Stoat always sees who speaks to whom, when, the approximate size and the members of groups.
- Server channels are not encrypted.
- A conversation is encrypted only if both people use TSStoat and accept.
- At first contact, a malicious instance can sit between you. Compare your safety number by another channel.
- A compromised computer or a malicious browser extension can read everything.

The [threat model](docs/THREAT_MODEL.md) gives the complete list.

### Build the program

You need Rust (the version in `rust-toolchain.toml` installs itself), clang, libclang, cmake, protoc, libsodium and Go.

```sh
cargo xtask ui --release
cargo build --release -p tsstoat
./target/release/tsstoat
```

### Check the code

```sh
cargo xtask tools    # once
cargo xtask verify   # every check
```

The tests use a simulated Stoat server. They never contact the real one.

### Documents

- [User guide](docs/USER_GUIDE.md#user-guide)
- [Threat model](docs/THREAT_MODEL.md)
- [Protocol](docs/PROTOCOL.md)
- [Local storage](docs/STORAGE.md)
- [Coverage of the Stoat API](docs/API_COVERAGE.md)
- [Architecture decisions](docs/adr/README.md)

### Licence

[AGPL-3.0-only](LICENSE). The tests contain [axe-core](crates/tss-web/tests/vendor/axe/README.md), under the MPL-2.0 licence. The program does not contain it.
