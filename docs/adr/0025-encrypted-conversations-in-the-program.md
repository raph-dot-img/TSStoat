# 0025: Encrypted conversations in the program

Status: accepted.

## Context

`secure` is synchronous and slow, and it needs the messages of a channel in their order. The page needs an answer at once, and the instance can give messages in any order.

## Decision

- The engine lives on its own thread (`CryptoHandle<Secure>`). `sealed::Book` is a copy in memory of what the page needs: states, decrypted lines, meaning of each sealed message. Each answer of the engine has a turn number, so a late answer cannot hide a newer state.
- The states are read before the first connection. If they cannot be read, every private conversation refuses clear text (I3).
- Each channel has one task that reads its sealed messages in order. It keeps a position in the history. After a disconnection, it reads everything after this position. A failed download stops the position, and the next connection tries again.
- An edit replaces the Stoat message when both the old and the new forms are short (SPEC 7.3). If not, it is a new message. An edit is complete: if its target was never read, the edit takes its place.
- Before it publishes an offer, the program reads the last page. An old offer in the history would win over the new one by the crossing rule. An acceptance from another installation of the same account makes the offer useless, so it is dropped.
- The program makes the keys at the first sign-in, because it must read the offers that arrive. A backup or a link package can replace them while nothing was published with them.
- An encrypted file stays in memory until Stoat has it. After a restart, the message says that its file is lost.
- When the user or the instance deletes a message, its text is also deleted here. The instance can thus erase lines, but it cannot change or read them.

- Before each try, a clear message checks the state again. It uses a client that never waits (`Client::without_waiting`), because the state can change during a wait for the rate limit.
- Only the ordered reader moves the position in the history. A message that this program sent says nothing about the ones before it.
- A missed message that still fails after three tries, with a working connection, counts as damaged. It must not hide the next ones. The page can ask for it again.
- During an import, and when the vault cannot be read, private conversations refuse clear text.

These four rules, and the ones about key changes in `docs/PROTOCOL.md`, section 4.5, come from the independent review at the end of phase 7. Its 18 findings have their tests in `crates/tss-core/tests/hostile.rs`, `crates/tss-core/tests/secure.rs` and `crates/tss-core/src/sealed.rs`.

## Consequences

- All the decrypted messages are in memory while the vault is open.
- A reply names one message only, as in the protocol.
- A timer erases the local copies. The ciphertext stays on Stoat, and the interface says so.
