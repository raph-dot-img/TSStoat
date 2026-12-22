# Construire TSStoat

## Ce qu'il faut installer

- `rustup`. Il installe seul la bonne version de Rust, qui est dans `rust-toolchain.toml`.
- Un compilateur C et C++, `clang` avec `libclang`, `cmake` et `protoc`.

| Système | Commande |
|---|---|
| Debian, Ubuntu | `sudo apt-get install clang libclang-dev cmake protobuf-compiler git` |
| macOS | `xcode-select --install`, puis `brew install cmake protobuf` |
| Windows | Visual Studio Build Tools (C++), puis `choco install cmake llvm protoc nasm git` |

Les cibles prévues sont Linux x86_64 et aarch64, macOS aarch64 et x86_64, et Windows x86_64. Construis sur le système de la cible : la compilation croisée n'est pas prévue.

## Construire pour toi

```sh
cargo xtask ui --release
cargo build --locked --release --package tsstoat
```

La première commande construit l'interface. La deuxième la met dans le programme. Le résultat est `target/release/tsstoat`.

Lance ensuite `tsstoat doctor` : il contrôle ton système et ne change rien.

## Contrôler le code

1. Installe aussi `libsodium` et Go. Installe Chromium pour les tests du navigateur, et donne son chemin dans `TSS_CHROMIUM`.
2. Installe les outils de contrôle : `cargo install --locked cargo-deny cargo-audit`.
3. Lance une fois `cargo xtask tools`. Il construit les outils officiels `age` et `minisign`.
4. Lance `cargo xtask verify`. La dernière ligne doit être `TSSTOAT VERIFY: PASS`.

## Fuzzing

Le fuzzing envoie des données au hasard à une fonction, pour trouver un arrêt brutal. Les cibles sont dans `crates/tss-crypto/fuzz`, `crates/tss-core/fuzz` et `crates/tss-stoat/fuzz`. Exemple pour les événements de Stoat :

```sh
cargo install --locked cargo-fuzz
cd crates/tss-stoat
mkdir -p fuzz/corpus/stoat_events
RUSTC_BOOTSTRAP=1 cargo fuzz run stoat_events fuzz/corpus/stoat_events fuzz/seeds/stoat_events \
  -- -max_total_time=600 -max_len=16384 -dict=fuzz/seeds/stoat_events.dict
```

`RUSTC_BOOTSTRAP=1` permet d'utiliser la version de Rust du projet au lieu d'une version « nightly ». Ne l'utilise pas pour un programme que tu distribues.

## Refaire le programme d'une release

`cargo xtask dist` construit le programme comme la CI, dans `target/dist`. Il enlève les chemins de ta machine. Les dates viennent du commit, pas de l'horloge.

Pour Linux, utilise la même image que la CI. L'image fixe le compilateur C et la plus vieille `glibc` acceptée (2.36). Exemple pour la version 1.2.3, avec Docker, sur une machine de la même architecture :

```sh
git clone --branch v1.2.3 https://github.com/raph-dot-img/TTStoat tsstoat && cd tsstoat
IMAGE=$(sed -n 's/^ *container: //p' .github/workflows/release.yml)
docker run --rm --volume "$PWD:/src" --workdir /src "$IMAGE" sh -c '
  apt-get update && apt-get install --yes clang libclang-dev cmake protobuf-compiler &&
  git config --global --add safe.directory /src &&
  cargo xtask dist'
sha256sum target/dist/tsstoat-*
```

Compare l'empreinte avec `SHA256SUMS`.

`cargo xtask inventory` refait les licences et les listes de composants. Il a besoin de `cargo install --locked cargo-cyclonedx@0.5.10`. Les listes contiennent un numéro ou une date de création : compare leur contenu, pas leur empreinte.

## Ce qui est reproductible, et ce qui ne l'est pas

Mesure du 22 décembre 2026, sous Linux x86_64 : `cargo xtask dist`, deux fois, sur la même machine et le même commit, dans deux dossiers différents. Les deux programmes sont identiques, octet par octet. La mesure entre deux machines et dans l'image Docker n'est pas encore faite.

Écarts connus :

- **Paquets Debian.** L'image est figée, mais `apt-get` installe la version du jour de `clang`, `cmake` et `protoc`. Une mise à jour de Debian peut changer `libclang`, qui sert à lire les en-têtes C.
- **macOS.** Le résultat dépend de la version de Xcode, et GitHub la met à jour. Personne n'a encore mesuré cette cible.
- **Windows.** Le compilateur de Microsoft n'a pas d'option équivalente pour enlever les chemins des fichiers C. Le programme peut donc contenir le chemin du dossier de construction. Personne n'a encore mesuré cette cible.
- **Dossier de Cargo.** Une dépendance de l'interface (`wasm_split_macros`) met dans le fichier WebAssembly une empreinte du chemin de `CARGO_HOME`. Deux dossiers différents donnent deux programmes différents. L'image Docker a toujours le même dossier.
- **Chemins.** Sous Linux et macOS, `cargo xtask dist` refuse un dossier avec une espace dans son chemin.
