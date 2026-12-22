# ADR 0204: replies, events and decisions can cross

Status: accepted, 2026-12-21

## Context
Commands travel over HTTP and events over a WebSocket. Nothing orders one with the other. The review of phase 5 showed four results of this: an old snapshot hid a key change, a lock was followed by late data, a decision applied to a key that the user had not seen, and a lost answer made a user send twice.

## Decision
- The page records the events that arrive during a request, and applies them again after the reply. Events carry whole values, so this is always safe. The backend must give an event for each change of an object that a reply can hold.
- Emptying the page stops all work in progress.
- A decision about security carries a reference to what was shown: `KeyRef`, `MembersRef`, `PreviewRef` or the fingerprint of a link package. The backend answers `Conflict` if it is not the current one.
- A new message carries a `RequestId`. A repeat is the same message.
- A draft remembers that it was written for an encrypted conversation. It needs a decision before it can leave in clear.
- The server runs a command to its end even if the page leaves.

## Rejected
A revision number in each object: it puts work in the program for each type, and the replay gives the same result.
