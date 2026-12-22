# Security

TSStoat has had **no external audit**. Do not use it where a failure could put someone in danger. It is an unofficial client, not affiliated with Stoat or Signal.

## Report a problem

Do not open a public issue for a security problem.

1. Open the [Security page](https://github.com/raph-dot-img/TTStoat/security) of the repository.
2. Choose "Report a vulnerability". Only the maintainer sees the report.
3. Say which version you use, what an attacker can do, and how to repeat it. Do not send a real token, key, passphrase or private message.

One person maintains this project in their free time, so there is no promised delay. If the button is absent, open an issue that says only that you want to report a problem in private.

A problem in Stoat itself, in libsignal, in age or in minisign goes to that project.

## Versions with corrections

Only the latest version gets corrections. `tsstoat update check` looks for it. The program never looks by itself.

## Check a download

1. Download the program, `SHA256SUMS` and `SHA256SUMS.minisig2` from the release into one folder.
2. With a version of TSStoat that you trust, run `tsstoat verify-release <program>`, with the name of the file that you downloaded.
3. For the first installation, use `minisign` 2.0 or later:

   ```sh
   minisign -V -m SHA256SUMS -P U0whm/ePLqb6zlMbLD0ESf47S/jiF0Nmhibo5KZqtIl0c1m95kQc3GUX
   sha256sum --check --ignore-missing SHA256SUMS
   ```

   The trusted comment must say `product=TSStoat version=` and the version that you downloaded. The same key signs other programs, so a valid signature is not enough.

Compare the key with the [copy on the site of the maintainer](https://canevet.eu/assets/clefs/Raphael_CANEVET.minisign2.pub).

## What is protected

`docs/THREAT_MODEL.md` gives the attacks that TSStoat covers and the limits. In short:

- Stoat always sees who talks to whom, when, and the approximate size.
- Server channels and clear conversations are not protected.
- Until two people compare their safety number in another way, a hostile instance can place itself between them.
- A compromised machine or a hostile browser extension can read everything.
