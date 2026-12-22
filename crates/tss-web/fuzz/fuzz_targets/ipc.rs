#![no_main]

use libfuzzer_sys::fuzz_target;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tss_ipc::{Command, Event, MediaRef, Reply, SessionRequest, StreamHello};

/// What is read can be written, and gives the same thing again.
fn check<T: DeserializeOwned + Serialize>(data: &[u8]) {
    let Ok(value) = serde_json::from_slice::<T>(data) else {
        return;
    };
    let text = serde_json::to_vec(&value).expect("a value that was read is written");
    let again: T = serde_json::from_slice(&text).expect("our own text is read");
    assert_eq!(serde_json::to_vec(&again).expect("written again"), text);
}

fuzz_target!(|data: &[u8]| {
    check::<Command>(data);
    check::<MediaRef>(data);
    check::<SessionRequest>(data);
    check::<StreamHello>(data);
    // The page reads these from the program, or from a program that took its port.
    check::<Event>(data);
    check::<Reply>(data);
});
