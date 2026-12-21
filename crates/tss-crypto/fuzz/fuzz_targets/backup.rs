#![no_main]

use libfuzzer_sys::fuzz_target;
use tss_crypto::wire::{AccountArchive, SignedArchive};

// What is inside a backup, after its decryption.
fuzz_target!(|data: &[u8]| {
    let _ = AccountArchive::decode(data);
    if let Ok(signed) = SignedArchive::decode(data) {
        let _ = AccountArchive::decode(&signed.payload);
    }
});
