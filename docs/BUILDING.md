# Build TSStoat

## What to install

- `rustup`. It installs the right version of Rust by itself, from `rust-toolchain.toml`.
- A C and C++ compiler, `clang` with `libclang`, `cmake` and `protoc`.

| System | Command |
|---|---|
| Debian, Ubuntu | `sudo apt-get install clang libclang-dev cmake protobuf-compiler git` |
| macOS | `xcode-select --install`, then `brew install cmake protobuf` |
| Windows | Visual Studio Build Tools (C++), then `choco install cmake llvm protoc nasm git` |

The planned targets are Linux x86_64 and aarch64, macOS aarch64 and x86_64, and Windows x86_64. Build on the system of the target: cross-compilation is not supported.

## Build for yourself

```sh
cargo xtask ui --release
cargo build --locked --release --package tsstoat
```

The first command builds the interface. The second one puts it in the program. The result is `target/release/tsstoat`.

Then run `tsstoat doctor`: it checks your system and changes nothing.

## Check the code

1. Also install `libsodium` and Go. Install Chromium for the browser tests, and give its path in `TSS_CHROMIUM`.
2. Install the checking tools: `cargo install --locked cargo-deny cargo-audit`.
3. Run `cargo xtask tools` once. It builds the official `age` and `minisign` tools.
4. Run `cargo xtask verify`. The last line must be `TSSTOAT VERIFY: PASS`.

## Fuzzing

Fuzzing sends random data to a function, to find a crash. The targets are in `crates/tss-crypto/fuzz`, `crates/tss-core/fuzz` and `crates/tss-stoat/fuzz`. Example for the Stoat events:

```sh
cargo install --locked cargo-fuzz
cd crates/tss-stoat
mkdir -p fuzz/corpus/stoat_events
RUSTC_BOOTSTRAP=1 cargo fuzz run stoat_events fuzz/corpus/stoat_events fuzz/seeds/stoat_events \
  -- -max_total_time=600 -max_len=16384 -dict=fuzz/seeds/stoat_events.dict
```

`RUSTC_BOOTSTRAP=1` permits the use of the project's Rust version instead of a "nightly" version. Do not use it for a program that you distribute.

## Rebuild the program of a release

`cargo xtask dist` builds the program as the CI does, in `target/dist`. It removes the paths of your machine. The dates come from the commit, not from the clock.

For Linux, use the same image as the CI. The image sets the C compiler and the oldest accepted `glibc` (2.36). Example for version 1.2.3, with Docker, on a machine of the same architecture:

```sh
git clone --branch v1.2.3 https://github.com/raph-dot-img/TTStoat tsstoat && cd tsstoat
IMAGE=$(sed -n 's/^ *container: //p' .github/workflows/release.yml)
docker run --rm --volume "$PWD:/src" --workdir /src "$IMAGE" sh -c '
  apt-get update && apt-get install --yes clang libclang-dev cmake protobuf-compiler &&
  git config --global --add safe.directory /src &&
  cargo xtask dist'
sha512sum target/dist/tsstoat-*
```

Compare the hash with `SHA512SUMS`.

`cargo xtask inventory` makes the licences and the lists of components again. It needs `cargo install --locked cargo-cyclonedx@0.5.10`. The lists contain a creation number or date: compare their content, not their hash.

## What is reproducible, and what is not

Measured on 22 December 2026, on Linux x86_64: `cargo xtask dist`, twice, on the same machine and the same commit, in two different directories. The two programs are identical, byte for byte. The measurement between two machines and in the Docker image is not done yet.

Known differences:

- **Debian packages.** The image is pinned, but `apt-get` installs the current version of `clang`, `cmake` and `protoc`. A Debian update can change `libclang`, which reads the C headers.
- **macOS.** The result depends on the version of Xcode, and GitHub updates it. Nobody has measured this target yet.
- **Windows.** The Microsoft compiler has no equivalent option to remove the paths of the C files. So the program can contain the path of the build directory. Nobody has measured this target yet.
- **Cargo directory.** A dependency of the interface (`wasm_split_macros`) puts a hash of the path of `CARGO_HOME` in the WebAssembly file. Two different directories give two different programs. The Docker image always has the same directory.
- **Paths.** On Linux and macOS, `cargo xtask dist` refuses a directory with a space in its path.
