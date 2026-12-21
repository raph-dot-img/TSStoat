#![no_main]

use libfuzzer_sys::fuzz_target;
use secrecy::SecretString;
use tss_crypto::open_backup;

fuzz_target!(|data: &[u8]| {
    assert!(open_backup(data, &SecretString::from("wrong"), None, 0).is_err());
});
