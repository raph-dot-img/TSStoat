#![no_main]

use libfuzzer_sys::fuzz_target;
use tss_crypto::wire::{Content, Envelope, Offer, decode_text};

fuzz_target!(|data: &[u8]| {
    if let Ok(envelope) = Envelope::decode(data) {
        // There is only one encoding of an envelope.
        assert_eq!(envelope.encode().as_deref(), Ok(data));
    }
    if let Ok(offer) = Offer::decode(data) {
        assert_eq!(offer.encode(), data);
    }
    let _ = Content::decode_padded(data);
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = decode_text(text);
    }
});
