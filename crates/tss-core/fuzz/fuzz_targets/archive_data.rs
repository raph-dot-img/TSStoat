#![no_main]

use libfuzzer_sys::fuzz_target;
use tss_core::secure::devices::check_data;

// The contacts, conversations and messages inside a backup or a link package.
fuzz_target!(|data: &[u8]| {
    let _ = check_data(data);
});
