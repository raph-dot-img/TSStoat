#![no_main]

use libfuzzer_sys::fuzz_target;
use tss_crypto::wire::{IdentityDocument, SignedIdentity};

fuzz_target!(|data: &[u8]| {
    if let Ok(document) = IdentityDocument::decode(data) {
        assert_eq!(document.encode(), data);
    }
    if let Ok(signed) = SignedIdentity::decode(data) {
        assert_eq!(signed.encode(), data);
    }
});
