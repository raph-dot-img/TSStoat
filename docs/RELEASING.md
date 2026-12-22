# Publish a version

The CI builds a draft release. It signs nothing and publishes nothing. The secret key stays on your machine, offline. It never goes into the repository, into the GitHub secrets or into a command of this project.

## Before the first release

1. Keep the repository public (done on 2026-12-22). In a private repository, `tsstoat update check` finds nothing. The provenance attestation can also fail.
2. In the settings of the repository, protect the `v*` tags: only you can create them, nobody can move them.
3. Turn on immutable releases, if GitHub offers them for your repository. A published release then no longer changes.
4. In the security settings of the repository, turn on private vulnerability reporting ("Private vulnerability reporting"). `SECURITY.md` sends people to that form.
5. If the address of the repository changes, change `RELEASES` in `crates/tsstoat/src/update.rs`. It is the only copy of the address in the code.
6. Install `minisign` 2.0 or later. Versions 0.12 and earlier do not know your key.

## Prepare the version

1. Compare the client with the online Stoat API: `docs/research/stoat.md`, section 1.
2. Change `version` in `[workspace.package]` of the file `Cargo.toml`. Run `cargo check` to update `Cargo.lock`.
3. Run `cargo xtask verify`. The last line must be `TSSTOAT VERIFY: PASS`.
4. Make the commit, then create and push the tag. Example for version 1.2.3:

   ```sh
   version=1.2.3
   git tag -a "v$version" -m "TSStoat $version"
   git push origin main "v$version"
   ```

5. Wait for the end of the "Release" workflow. It creates a draft with 10 files:
   - 5 programs, `tsstoat-1.2.3-<target>`;
   - the licences of the dependencies, `tsstoat-1.2.3-licenses.txt`, and those of the Rust standard library, `tsstoat-1.2.3-licenses-rust.html`;
   - 2 lists of components (SBOM), for the program and for the interface;
   - `SHA512SUMS`.

## Check

Your signature says: "these files come from my code". So check the files before you sign.

1. Download the whole draft into an empty directory:

   ```sh
   mkdir "release-$version" && cd "release-$version"
   gh release download "v$version" --repo raph-dot-img/TSStoat
   ```

2. Check the files. `sha512sum` must print `OK` 9 times. On macOS, use `shasum -a 512 -c`:

   ```sh
   wc -l SHA512SUMS
   sha512sum --check SHA512SUMS
   ```

3. Check the provenance. Each file must come from this workflow and from this tag:

   ```sh
   for file in tsstoat-*; do
     gh attestation verify "$file" --repo raph-dot-img/TSStoat \
       --signer-workflow raph-dot-img/TSStoat/.github/workflows/release.yml \
       --source-ref "refs/tags/v$version" || break
   done
   ```

4. Check that the tag points to your commit: `git ls-remote origin "refs/tags/v$version^{}"` and `git rev-parse "v$version^{commit}"` must give the same value.
5. Build the program for Linux yourself, then compare the hashes: `docs/BUILDING.md`, "Rebuild the program of a release". It is the only check that does not trust GitHub.
6. Start the program for your machine and do a quick test.

If there is a difference, do not sign. Delete the draft and look for the cause.

## Sign

1. Copy `SHA512SUMS` to the machine that has the secret key.
2. Read the file. It must have 9 lines, all with the right version.
3. Sign. The trusted comment is mandatory, because the key signs every version. Give the key of TSStoat with `-s`: without it, `minisign` takes your default key, and the program refuses the signature:

   ```sh
   version=1.2.3
   minisign -S -s <path>/tsstoat.minisign2.key -m SHA512SUMS -t "product=TSStoat version=$version"
   ```

   `minisign` asks for the password and writes `SHA512SUMS.minisig2`.
4. Copy `SHA512SUMS.minisig2` into the directory of the release.
5. Check the signature with two different programs:

   ```sh
   minisign -V -m SHA512SUMS -p <repository>/keys/release.minisign2.pub
   <repository>/target/dist/tsstoat-<version>-<target> verify-release SHA512SUMS
   ```

   The second command comes from your own build. It checks the signature, the product, the version and the 9 files.

## Publish

1. Add the signature to the draft:

   ```sh
   gh release upload "v$version" SHA512SUMS.minisig2 --repo raph-dot-img/TSStoat
   ```

2. Write the release notes on the page of the draft. State the known limits clearly.
3. Publish the draft as the latest version. `tsstoat update check` reads only the "latest release" of GitHub.
4. With the old version of the program, run `tsstoat update check`. It must find the new one.

Never remove the signature of a published version, and never replace its files. To correct an error, publish a version with a higher number. The program refuses a lower number.

## What the update check does not detect

A person who controls the GitHub page cannot make the program accept a fake one. But they can hide a new version: the program then answers "you have the latest version". So also announce security fixes elsewhere, for example on your website.

## Replace the release key

The program contains the public key. It never downloads it. So an old version refuses everything that the new key signs: each person must install the new version by hand once.

### Key lost, but not stolen

The versions already published stay safe.

1. Create a new pair offline, in new files: `minisign -G -p tsstoat.minisign2.pub -s tsstoat.minisign2.key`. Keep an encrypted backup copy in another place.
2. Replace the public key on your website. Write the date and the reason.
3. Make the changes in the repository:
   - `keys/release.minisign2.pub`;
   - the key and its identifier in `SPEC.md`, section 11.
4. Run `cargo xtask verify`, then publish a new version with the procedure of this document.
5. In the release notes, say that `update check` will refuse this version. Explain the installation by hand. Give the new key and the link to your website.

### Key stolen, or in doubt

A thief can sign a fake TSStoat. The key signs nothing else, so your other software is not affected. The thief must still get the file to people, for example with your GitHub account. Act fast and in this order:

1. Secure your GitHub account: change the password, close the sessions, delete the tokens, check the SSH keys and the two-factor authentication.
2. Check the latest release and the tags. Compare them with your local copies. Delete what does not come from you.
3. Announce the theft on your website and on the page of the repository. Give the identifier of the old key and the date of the last safe signature. Ask people to stop using `update check` with the old versions.
4. Remove the old key from your website. Keep its identifier in the announcement.
5. Do the steps of "Key lost".

Minisign has no revocation list. So the old versions will always accept the old key. Only the announcement protects the people who use them.
