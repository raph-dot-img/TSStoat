# 0026: Settings of the Stoat account

Status: accepted, 2026-12-23. Requested by the maintainer for version 0.2.

## Context

Version 0.1 sent the user to the official client to change the username, the e-mail, the password or the second factor. The API offers these functions, and `tss-stoat` already had them. SPEC.md, section 10, asks only for the login and the sessions.

Invariant I2 says that the page receives no private key, no session state and no token. The key of an authenticator application and the recovery codes are none of these, but they are secrets, and they are useless if the user does not see them.

## Decision

- The page shows the key and the codes, after a proof of identity that Stoat checks. The program writes them to no file, no event and no log. Closing the tab drops them.
- One order gives the recovery codes and the key together. The page shows the key only after the user says that the codes are safe. If codes already exist, the program shows them and does not replace them: a try that stopped half-way leaves no unknown codes.
- The program makes the QR code. The key must be Base32 text of a reasonable length and the codes must be ASCII, or the program refuses the answer (I6).
- A change whose answer is lost gives its own error: the change may be done. The program never repeats the call alone.
- The orders that change the account wait for their turn. Stoat reads the whole account and writes it back, so two orders at the same time could undo each other.
- New recovery codes kill the old ones. If the user leaves without the confirmation, or if the answer is lost, a notice stays on the screen until it is closed.
- The program checks the length of the passwords before it asks for a ticket, because Stoat takes a recovery code when it gives the ticket, even if the change then fails.
- A call that carries a ticket is never sent twice after a lost answer.
- One click makes one order (I9). An order can make several calls, because a ticket of Stoat serves once.
- The creation of an account, a forgotten password and the deletion of an account stay in the official client. The first two need a CAPTCHA or an e-mail link, and the last one cannot be undone.

## Limits

- If the vault locks while new recovery codes are on their way, the notice is lost. **Show the codes** still gives them.
- The clipboard of the system gets the key or the codes if the user clicks **Copy**. Other programs can read it.
- The instance knows the password, the key and the codes. This protects the account from other people, not from the instance.
- The tests use the simulated server only. The rules of the real server come from the frozen specification and from the published `authifier` 1.0.16 and `rocket_authifier` crates, which can differ from production.
