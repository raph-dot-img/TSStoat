# ADR 0101: proxy and Tor

Status: accepted, 2026-12-23. It completes ADR 0100.

## Context

The maintainer wants all the traffic to go through a proxy when the user asks for it, with the address of Tor already filled in, before the very first connection, and with as few leaks as possible.

## Decision

- **Three routes: direct, Tor, other SOCKS5 proxy.** Direct is the default. `127.0.0.1:9050` is filled in; Tor Browser uses the port 9150.
- **No way back to a direct connection.** The route is a part of the network settings of a client, not a property of one try. If the proxy does not answer, the program stays offline and tries the proxy again.
- **The proxy resolves the names.** With a proxy, our resolver refuses every name. A forgotten path fails instead of asking the DNS.
- **The address of the proxy is an IP address and a port.** The name of a proxy would need a DNS question before the proxy.
- **One place builds the HTTP clients** (`tss_stoat::client_builder`), for the API, the files and `update check`. The event connection uses the SOCKS5 code of the same library.
- **Certificates are checked in the program.** The verifier of Windows and macOS can ask the authority if a certificate is revoked. This question avoids the proxy and names the site. Behind a proxy, `rustls` checks the certificates with the authorities of the system and of Mozilla. When both know an authority, the copy of Mozilla wins, because it keeps the domains to which Mozilla limits it. The direct route keeps the verifier of the system.
- **Circuits.** Tor separates the connections that give different SOCKS names. The program takes a new random name at each unlock and at each change of route, so two profiles never share a circuit. HTTP and events of one account share it: they carry the same session token.
- **The route is in the vault, but not in the settings.** A backup, a link package or an old page can replace the settings. None of them may put the program back on a direct connection. A damaged value keeps the vault closed.
- **A lock, a sign-out or a change of route ends every call of the old connection**, also a download that outlives the page.
- **A change locks the vault when an account is connected.** The lock already ends the connections and the owner of the encryption state. A second way to replace this owner could use a key twice (I8).
- **Onion addresses are refused without Tor**, because a DNS question would name the site. This includes another SOCKS5 proxy.
- **`update check` cannot read the vault.** Without an option, it says that GitHub will see the IP address, and asks. `--tor`, `--proxy=<address>` and `--direct` answer in advance.

## Limits

- No password for the proxy, and no HTTP proxy.
- Behind a proxy, the program cannot see the address of a name. It refuses private IP addresses and clearly local names, but a hostile instance can give a public name that leads to the private network **of the proxy**. Tor refuses private addresses itself.
- Behind a proxy, revoked certificates are not detected, and an authority that the user removed from the system stays accepted if Mozilla accepts it.
- The browser opens the links, without the proxy. The interface says so.
- The local interface stays on `127.0.0.1`. It never uses the proxy.
- Version 0.1.0 opens the same vault but does not know this setting. If an account is signed in, it connects directly at the unlock. The user must sign out before a return to it.
- Behind a proxy, `SSL_CERT_FILE` and `SSL_CERT_DIR` replace the authorities of the system, on Windows and macOS too.
- An instance whose address is an IPv6 number does not work behind a proxy: reqwest refuses it. Nothing leaves.
- The form sends the route, then the sign-in. If another page of the same user changes the route between the two, the sign-in uses the route of that page.
- A sign-in through a proxy that never answers can delay a lock by about two minutes.
