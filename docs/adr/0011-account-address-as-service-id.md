# ADR 0011: derive a UUID as the libsignal address name

libsignal binds the sender and recipient addresses into the MAC of a PreKey message only if both names parse as service IDs. With a Stoat ID it omits the check without an error. It also recognises two devices of one account only with service IDs.

TSStoat derives a version 8 UUID from SHA-256 of the instance and the user ID (`docs/PROTOCOL.md`, 1.2). The hash separates two instances that use the same user ID. We still compare the instance, the channel and the sender inside the encrypted content.
