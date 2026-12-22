#![no_main]

use std::sync::LazyLock;

use libfuzzer_sys::fuzz_target;
use tss_crypto::LinkRequest;

static REQUEST: LazyLock<LinkRequest> = LazyLock::new(LinkRequest::new);

// The file that a new device receives, before its decryption.
fuzz_target!(|data: &[u8]| {
    assert!(REQUEST.open(data, 1_798_000_000_000).is_err());
});
