# Threat model

This document says what TSStoat protects, against whom, and where the protection stops. It describes the design in `SPEC.md`. `docs/INVARIANTS.md` lists the proof of each invariant. A protection without a proof there must be read as a goal, not as a fact.

TSStoat has had **no external audit**. Do not use it where a failure could put someone in danger.

## 1. Assets

| Asset | Where it lives |
|---|---|
| Text and files of encrypted conversations | Memory, encrypted database |
| Private keys: libsignal identity, prekeys, sessions, Sender Keys, minisign key | Memory of the program, encrypted database |
| Stoat session token | Memory of the program, encrypted database |
| Vault passphrase | Typed in the interface, sent once to the program. Our copies are erased; see limit 5 |
| Master key of the vault | `vault.age`, memory while unlocked |
| Verified state of contacts | Encrypted database |
| Local session token of the interface | Memory of the program, `sessionStorage` of one tab |
| Social graph and history of clear conversations | Memory, encrypted database. **Stoat also has them** |

## 2. Trust boundaries

1. **Program and Stoat instance.** All that comes from the instance is hostile: author, channel, members, order, size, type.
2. **Program and browser page.** The page is less trusted than the program. It gets displayable data, never a private key, session state or Stoat token (I2).
3. **Browser page and other origins.** Other sites run in the same browser.
4. **Program and other users of the machine.** They can open TCP connections to `127.0.0.1` and list processes.
5. **Program and disk.** The disk can be copied while the vault is locked.
6. **Message content and interface.** A contact chooses the bytes that we parse and show.

## 3. Adversaries and answers

### A. The Stoat instance, passive or active

| Attack | Answer | What remains |
|---|---|---|
| Reads messages | libsignal for text, age for files, in encrypted conversations | Clear conversations and server channels are readable. Metadata is visible |
| Modifies a ciphertext | Authenticated encryption; rejected | The instance can always destroy a message |
| Replays a message, or moves it to another channel | Ratchet, logical ID, and comparison of instance, channel and sender after decryption | None known |
| Deletes, delays or reorders | Nothing can prevent it | The user can miss a message without notice |
| Substitutes keys in the first exchange | Safety number comparison | **Until the comparison, an active instance can sit between the two people** |
| Substitutes keys later | Key change blocks sending (I5). A decision names the exact key that was shown, so it cannot apply to another one | The user must not confirm without checking |
| Adds a ghost member to a group | Each new member or device blocks sending until confirmation | The user must read the list |
| Injects a clear message in an encrypted conversation | Red alert; never shown as protected | |
| Forces a return to clear text | End of encryption is asked in an encrypted message and confirmed by each side (I3) | |
| Sends huge, deep or malformed data | Strict bounds before decoding, fuzzing | Denial of service of one account stays possible |
| Makes the program contact another host | Media relay limited to the hosts announced by the instance, private addresses blocked, no cross-host redirect | Without a proxy, the instance knows the IP address of the user |
| Makes the program act alone | Each write needs a user action (I9) | |

### B. A network observer, including one who stores traffic

- HTTPS protects the link with the instance. PQXDH and the post-quantum ratchet protect encrypted messages if the traffic is stored for a future quantum computer.
- Each file has its own age identity, of the post-quantum type of the `age` crate. It travels only inside a libsignal message. Its public recipient is never published, not even in a log: this keeps the file secret even if the public-key algorithm falls.
- The observer sees the instance, times and volumes. With Tor, the observer near the user sees Tor instead of the instance.

**Optional proxy (Tor or SOCKS5).** API, events, files and names all go through it, or nothing leaves (ADR 0101). What remains:

- Tor hides the IP address, not the account: the instance still knows who signs in, when, and with whom they speak. An account that was used once without Tor is already linked to an IP address.
- Somebody who sees both ends of Tor can compare times and volumes.
- A SOCKS5 proxy that is not Tor knows the IP address of the user and the servers. If it is on another machine, the network between the two sees them too. The content stays under HTTPS.
- The links open in the browser, outside of the proxy.
- `tsstoat update check` has its own options. Without them, it asks before a direct connection.
- Behind a proxy, a revoked certificate is not detected: the question to the authority would avoid the proxy.

### C. A malicious web site in the same browser

| Attack | Answer |
|---|---|
| DNS rebinding | Exact `Host` check |
| Requests to the local port | Exact `Origin` on each write and on the WebSocket, no CORS, token in `Authorization`, no cookie |
| Iframe and clickjacking | `frame-ancestors 'none'`, `X-Frame-Options: DENY` |
| Reference to our window | `Cross-Origin-Opener-Policy: same-origin` |
| Inclusion of our resources | `Cross-Origin-Resource-Policy: same-origin`, `nosniff` |
| Guess of the token | 256 random bits, constant-time comparison |

What remains: a site can find out that a program listens on the port, by timing. It cannot learn that it is TSStoat from a readable response.

### D. Another user of the same machine

- The server listens on `127.0.0.1` only. Another local user can connect, but gets only the static page without a token.
- The one-time token is never in process arguments. It is in a `0600` file that is deleted after use, and it expires after 60 seconds.
- With `--no-open`, the address with the token is printed in the terminal. Whoever sees the terminal within 60 seconds can use it, once.
- A token does not unlock the vault: the passphrase is still needed.
- Directories are `0700` and files `0600` on Unix; on Windows the ACL is limited to the user.
- The page shows the key of the authenticator application and the recovery codes, on request and after a proof of identity. The program does not save them. The clipboard gets them only if the user clicks Copy, and other programs can read it (ADR 0026).
- After the program stops, another program can take its port. The page then sends nothing: the event stream must first repeat a secret that only our program knows. **A page that is loaded again, or opened by hand, comes from whoever holds the port.** Always open the interface from TSStoat, and never type the passphrase in a page that you opened yourself.
- Connections are limited in number and in time. Another user can still take all the places and make the interface slow or unavailable.
- **An administrator of the machine is not covered.**

### E. A thief of the disk

- `vault.age` protects the master key with the passphrase (scrypt). Records use XChaCha20-Poly1305, bound to their table, key and version. A record copied to another row is rejected.
- The strength is that of the passphrase. A weak one can be found by trying.
- The thief sees file sizes, dates and the number of records. The thief can put back an old copy of the whole directory: we cannot detect this alone.
- **Swap and hibernation can write memory to the disk in clear.** Use full-disk encryption.
- Deleted data can stay on an SSD.

### F. A hostile contact

- Markdown becomes typed nodes. The page never receives HTML to insert. Trusted Types and the CSP block injection as a second layer.
- Links: `http`, `https` and `mailto` only, with the real address shown before opening.
- SVG, HTML and PDF are never shown in the page.
- Bidirectional and invisible characters in names and links are signalled.
- No link preview in an encrypted conversation: it would tell a site that the message was read.
- A contact can always copy, photograph or publish what they receive. Timed messages do not change this, and the encrypted copy stays on the server.

## 4. Limits, without softening

1. **Stoat always sees metadata**: who speaks to whom, when, approximate size, members of groups. Padding hides the exact size only.
2. **The first contact is trust on first use (TOFU).** An active instance can intercept it until both people compare the safety number by another channel. A minisign signature received through Stoat does not solve this by itself.
3. **A compromised machine is not covered**: malware, debugger, keylogger, administrator.
4. **A malicious browser extension is not covered.** An extension that can read all pages can read messages and the passphrase as it is typed.
5. **Browser memory is not under our control.** We empty the page on lock, but we cannot prove that the browser erased its memory. WebAssembly memory is not wiped by the browser on request. The network buffers of the browser and of the local server also hold what the user typed, and nothing erases them. The browser can offer to save the passphrase: refuse, or it is only as safe as the browser. A browser can also ask its maker if a password that you type leaked before. Chrome does this with Google, unless you turn it off in its security settings.
6. **Server channels and clear conversations are not protected.**
7. Group Sender Keys recover less well after a compromise than pairwise sessions.
8. A stolen, unlocked device knows the account identity key. Revocation needs a new identity.
9. Decryption proves the account key, not the human in front of the keyboard.
10. The names "TSStoat" and "🔒" in the transport messages show the instance that encryption is used.
11. No external audit.

## 5. Out of scope

Complete anonymity (the proxy hides an address, nothing more), censorship resistance, protection of the Stoat account itself (its password and MFA), availability of the instance, and side channels in the hardware.

## 6. Local interface: rules that a review must check

- The page never receives a type that can hold a private key or the Stoat token. `tss-ipc` has no such type.
- Every route except the static files and the exchange of the one-time token requires the session token.
- An error sent to the page contains a stable code, not internal text.
- Lock erases session keys in the program, closes the event stream and empties the page.
- When the program stops, the page empties itself: at once if it closes, after 5 seconds if it crashes.
- When a reply and an event cross, the event wins (ADR 0204).
- `Host`, `Origin` and token checks run in one layer that covers all routes, so that a new route cannot forget them.
