//! State of a private conversation, and the only way to make a clear message.
//!
//! The transitions are the table of `docs/PROTOCOL.md`, section 4.5.

use serde::{Deserialize, Serialize};
use tss_stoat::Id;
use zeroize::Zeroize;

/// State of the encryption of one conversation. It is stored encrypted.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    #[default]
    Plain,
    /// `offer` is the Stoat message that holds our offer.
    OfferSent {
        offer: Id,
    },
    /// `offer` is the Stoat message that holds the offer of the peer.
    OfferReceived {
        offer: Id,
    },
    Encrypted {
        /// Who asked to end the encryption, if somebody did.
        end: Option<Side>,
    },
    KeyChanged,
    NeedsRekey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    Local,
    Peer,
}

/// What the next message will be. The interface always shows it (I4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Privacy {
    Clear,
    Encrypted,
    /// Nothing can be sent: a key changed, or no session is usable.
    Blocked,
}

/// Something that can change the state. An event about an offer or an
/// acceptance means that `tss-crypto` has accepted it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Our offer is on Stoat, as this message.
    OfferPublished(Id),
    OfferReceived(Id),
    /// The user cancelled our offer, or declined the offer of the peer.
    OfferDropped,
    OfferExpired,
    /// The user accepted the offer of the peer.
    OfferAccepted,
    AcceptanceReceived,
    NoUsableSession,
    /// The identity key of the peer is not the stored one.
    IdentityChanged,
    /// The user confirmed the new key.
    NewKeyConfirmed,
    /// The user refused the new key: the stored key stays.
    NewKeyRefused,
    /// A genuine encrypted message arrived, from the peer or from another device
    /// of this account. The conversation is encrypted, even if this device does
    /// not know why.
    EncryptedReceived,
    /// The user asked to end the encryption, or confirmed the request of the peer.
    EndRequestedByUser,
    /// The peer asked, or confirmed, inside an encrypted message.
    EndReceived,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("this action is not possible in the current state of the conversation")]
pub struct NotAllowed;

impl State {
    #[must_use]
    pub const fn privacy(&self) -> Privacy {
        match self {
            Self::Plain | Self::OfferSent { .. } | Self::OfferReceived { .. } => Privacy::Clear,
            Self::Encrypted { .. } => Privacy::Encrypted,
            Self::KeyChanged | Self::NeedsRekey => Privacy::Blocked,
        }
    }

    /// Gives the next state. A refused event changes nothing.
    pub fn next(&self, event: Event) -> Result<Self, NotAllowed> {
        const ENCRYPTED: State = State::Encrypted { end: None };
        Ok(match (self, event) {
            (_, Event::IdentityChanged) => Self::KeyChanged,

            (Self::Plain, Event::OfferPublished(offer)) => Self::OfferSent { offer },
            (Self::Plain, Event::OfferReceived(offer)) => Self::OfferReceived { offer },

            (Self::OfferSent { .. }, Event::OfferDropped | Event::OfferExpired) => Self::Plain,
            (Self::OfferSent { .. }, Event::AcceptanceReceived) => ENCRYPTED,
            // Two offers crossed: both sides keep the smaller Stoat ID.
            (Self::OfferSent { offer: ours }, Event::OfferReceived(theirs)) => {
                if theirs < *ours {
                    Self::OfferReceived { offer: theirs }
                } else {
                    self.clone()
                }
            }
            // The same crossing, when the offer of the peer arrives before the
            // server has confirmed ours.
            (Self::OfferReceived { offer: theirs }, Event::OfferPublished(ours)) => {
                if ours < *theirs {
                    Self::OfferSent { offer: ours }
                } else {
                    self.clone()
                }
            }

            (Self::OfferReceived { .. }, Event::OfferAccepted) => ENCRYPTED,
            (Self::OfferReceived { .. }, Event::OfferDropped | Event::OfferExpired) => Self::Plain,
            (Self::OfferReceived { offer: old }, Event::OfferReceived(new)) => {
                Self::OfferReceived {
                    offer: old.clone().max(new),
                }
            }

            // Renewal, or a new device: the conversation stays encrypted.
            (
                Self::Encrypted { .. },
                Event::OfferPublished(_)
                | Event::OfferReceived(_)
                | Event::OfferDropped
                | Event::OfferExpired,
            ) => self.clone(),
            // A request to end the encryption was about the keys before.
            (Self::Encrypted { .. }, Event::OfferAccepted | Event::AcceptanceReceived) => ENCRYPTED,
            (Self::Encrypted { .. }, Event::NoUsableSession) => Self::NeedsRekey,
            (
                Self::Encrypted {
                    end: Some(Side::Peer),
                },
                Event::EndRequestedByUser,
            )
            | (
                Self::Encrypted {
                    end: Some(Side::Local),
                },
                Event::EndReceived,
            ) => Self::Plain,
            (Self::Encrypted { .. }, Event::EndRequestedByUser) => Self::Encrypted {
                end: Some(Side::Local),
            },
            (Self::Encrypted { .. }, Event::EndReceived) => Self::Encrypted {
                end: Some(Side::Peer),
            },

            (
                Self::NeedsRekey,
                Event::OfferPublished(_)
                | Event::OfferReceived(_)
                | Event::OfferDropped
                | Event::OfferExpired
                | Event::NoUsableSession,
            ) => Self::NeedsRekey,
            (Self::NeedsRekey, Event::AcceptanceReceived | Event::OfferAccepted) => ENCRYPTED,

            (Self::KeyChanged, Event::NewKeyConfirmed | Event::NewKeyRefused) => Self::NeedsRekey,

            (
                Self::Plain | Self::OfferSent { .. } | Self::OfferReceived { .. },
                Event::EncryptedReceived,
            ) => Self::NeedsRekey,
            (_, Event::EncryptedReceived) => self.clone(),

            _ => return Err(NotAllowed),
        })
    }

    /// Permits a clear message. This is the only constructor of
    /// [`PlaintextOutbound`] (I3).
    ///
    /// `seen` is what the interface showed when the user pressed "send". If the
    /// state changed since, nothing is sent (I4).
    pub fn permit_clear(
        &self,
        seen: Privacy,
        text: String,
    ) -> Result<PlaintextOutbound, NotAllowed> {
        if self.privacy() == Privacy::Clear && seen == Privacy::Clear {
            Ok(PlaintextOutbound { text })
        } else {
            Err(NotAllowed)
        }
    }
}

/// A message that Stoat will be able to read.
///
/// ```compile_fail
/// let forged = tss_core::conversation::PlaintextOutbound { text: String::new() };
/// ```
pub struct PlaintextOutbound {
    text: String,
}

impl PlaintextOutbound {
    pub(crate) fn text(&self) -> &str {
        &self.text
    }
}

impl Drop for PlaintextOutbound {
    fn drop(&mut self) {
        self.text.zeroize();
    }
}

impl std::fmt::Debug for PlaintextOutbound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PlaintextOutbound(..)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u8) -> Id {
        Id::parse(format!("01ARZ3NDEKTSV4RRFFQ69G5FA{n}")).unwrap()
    }

    fn sent(n: u8) -> State {
        State::OfferSent { offer: id(n) }
    }

    fn received(n: u8) -> State {
        State::OfferReceived { offer: id(n) }
    }

    fn encrypted(end: Option<Side>) -> State {
        State::Encrypted { end }
    }

    fn states() -> Vec<State> {
        vec![
            State::Plain,
            sent(5),
            received(5),
            encrypted(None),
            encrypted(Some(Side::Local)),
            encrypted(Some(Side::Peer)),
            State::KeyChanged,
            State::NeedsRekey,
        ]
    }

    fn events() -> Vec<Event> {
        vec![
            Event::OfferPublished(id(3)),
            Event::OfferPublished(id(7)),
            Event::OfferReceived(id(3)),
            Event::OfferReceived(id(7)),
            Event::OfferDropped,
            Event::OfferExpired,
            Event::OfferAccepted,
            Event::AcceptanceReceived,
            Event::NoUsableSession,
            Event::IdentityChanged,
            Event::NewKeyConfirmed,
            Event::EndRequestedByUser,
            Event::EndReceived,
            Event::NewKeyRefused,
            Event::EncryptedReceived,
        ]
    }

    /// Every pair of state and event, permitted or refused (`None`).
    #[test]
    fn complete_transition_table() {
        let (plain, changed, rekey) = (State::Plain, State::KeyChanged, State::NeedsRekey);
        let (local, peer) = (Some(Side::Local), Some(Side::Peer));
        let encrypted_row = |end: Option<Side>, by_user: State, by_peer: State| {
            let same = Some(encrypted(end));
            vec![
                same.clone(),
                same.clone(),
                same.clone(),
                same.clone(),
                same.clone(),
                same,
                Some(encrypted(None)),
                Some(encrypted(None)),
                Some(rekey.clone()),
                Some(changed.clone()),
                None,
                Some(by_user),
                Some(by_peer),
                None,
                Some(encrypted(end)),
            ]
        };
        let to_plain = Some(plain.clone());
        let to_encrypted = Some(encrypted(None));
        let to_changed = Some(changed.clone());
        let to_rekey = Some(rekey.clone());
        #[rustfmt::skip]
        let table: Vec<Vec<Option<State>>> = vec![
            // Published 3 and 7, received 3 and 7, dropped, expired, accepted,
            // acceptance, no session, identity, confirmed, end by user, by peer,
            // refused, encrypted message.
            vec![Some(sent(3)), Some(sent(7)), Some(received(3)), Some(received(7)), None, None,
                 None, None, None, to_changed.clone(), None, None, None, None, to_rekey.clone()],
            vec![None, None, Some(received(3)), Some(sent(5)), to_plain.clone(), to_plain.clone(),
                 None, to_encrypted.clone(), None, to_changed.clone(), None, None, None, None,
                 to_rekey.clone()],
            vec![Some(sent(3)), Some(received(5)), Some(received(5)), Some(received(7)),
                 to_plain.clone(), to_plain, to_encrypted.clone(), None, None, to_changed.clone(),
                 None, None, None, None, to_rekey.clone()],
            encrypted_row(None, encrypted(local), encrypted(peer)),
            encrypted_row(local, encrypted(local), plain.clone()),
            encrypted_row(peer, plain, encrypted(peer)),
            vec![None, None, None, None, None, None, None, None, None, to_changed.clone(),
                 to_rekey.clone(), None, None, to_rekey.clone(), to_changed.clone()],
            vec![to_rekey.clone(), to_rekey.clone(), to_rekey.clone(), to_rekey.clone(),
                 to_rekey.clone(), to_rekey.clone(), to_encrypted.clone(), to_encrypted,
                 to_rekey.clone(), to_changed, None, None, None, None, to_rekey],
        ];
        assert_eq!(table.len(), states().len());
        for (state, row) in states().iter().zip(&table) {
            assert_eq!(row.len(), events().len());
            for (event, expected) in events().into_iter().zip(row) {
                let found = state.next(event.clone()).ok();
                assert_eq!(&found, expected, "{state:?} + {event:?}");
            }
        }
    }

    /// Only an end that both sides asked for leads back to clear text.
    #[test]
    fn i3_protected_states_never_become_clear_alone() {
        for state in states() {
            if state.privacy() == Privacy::Clear {
                continue;
            }
            for event in events() {
                let Ok(next) = state.next(event.clone()) else {
                    continue;
                };
                let both_asked = matches!(
                    (&state, &event),
                    (
                        State::Encrypted {
                            end: Some(Side::Peer)
                        },
                        Event::EndRequestedByUser
                    ) | (
                        State::Encrypted {
                            end: Some(Side::Local)
                        },
                        Event::EndReceived
                    )
                );
                assert_eq!(next.privacy() == Privacy::Clear, both_asked, "{event:?}");
            }
        }
    }

    #[test]
    fn i3_clear_text_needs_a_clear_state_that_the_user_saw() {
        for state in states() {
            for seen in [Privacy::Clear, Privacy::Encrypted, Privacy::Blocked] {
                let permitted = state.permit_clear(seen, "x".into()).is_ok();
                let expected = state.privacy() == Privacy::Clear && seen == Privacy::Clear;
                assert_eq!(permitted, expected, "{state:?} {seen:?}");
            }
        }
    }

    #[test]
    fn i5_a_key_change_blocks_until_confirmation_and_rekey() {
        for state in states() {
            let changed = state.next(Event::IdentityChanged).unwrap();
            assert_eq!(changed.privacy(), Privacy::Blocked);
            let confirmed = changed.next(Event::NewKeyConfirmed).unwrap();
            assert_eq!(confirmed.privacy(), Privacy::Blocked);
        }
    }

    #[test]
    fn crossed_offers_end_the_same_way_on_both_sides() {
        let (alice, bob) = (id(3), id(7));
        // Whatever the order of arrival, the offer of Alice wins.
        let run = |events: [Event; 2]| {
            events
                .into_iter()
                .fold(State::Plain, |state, event| state.next(event).unwrap())
        };
        let ours = Event::OfferPublished(alice.clone());
        let theirs = Event::OfferReceived(bob.clone());
        assert_eq!(run([ours.clone(), theirs.clone()]), sent(3));
        assert_eq!(run([theirs, ours]), sent(3));
        let ours = Event::OfferPublished(bob);
        let theirs = Event::OfferReceived(alice);
        assert_eq!(run([ours.clone(), theirs.clone()]), received(3));
        assert_eq!(run([theirs, ours]), received(3));
    }

    #[test]
    fn i7_debug_output_hides_the_text() {
        let message = State::Plain
            .permit_clear(Privacy::Clear, "MARKER".into())
            .unwrap();
        assert_eq!(format!("{message:?}"), "PlaintextOutbound(..)");
    }
}
