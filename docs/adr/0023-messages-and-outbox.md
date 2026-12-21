# ADR 0023: names, order and restart of messages

Status: accepted, 2026-12-21

## Context
The page must show a message from the click, before Stoat gives it an identifier. A lost answer must not make a second message, and nothing may leave without a click (I9).

## Decision
- The name of a sent message is the nonce of its outbox item, until the vault is locked. Then it is the Stoat identifier.
- Each channel has one task that sends its messages in the order of the clicks. A refused message waits for the user and does not hold the others.
- An echo of the instance with our author and our nonce proves the delivery, whatever the answer to the send was.
- After a restart, the outbox is shown but nothing leaves: the user clicks "try again". A message with an unknown result is first searched in the history.
- Files that did not leave stay only in memory (I7). After a restart, their message keeps its text and says that the files are lost.
- Clear messages are not stored on the disk. The local search covers the ones read since the vault was opened. Encrypted messages are stored, because nobody can decrypt them twice.
- Nothing goes to the page after the change of phase of a lock: one lock protects the account, and closing it stops the events.

## Rejected
- Sending the outbox by itself at the next start: a message of last week would leave without a click today.
- Keeping clear messages on the disk to read them offline: more private data at rest, for a small gain.
