#![no_main]
//! The sync message decoder never panics on any frame, whatever it accepts encodes to bytes it
//! reads back the same, and chunks it accepts never crash the reassembler.
use cy_sync::{Message, Reassembler};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(message) = Message::decode(data) else {
        return;
    };
    let again = Message::decode(&message.encode()).expect("a decoded message encodes readably");
    assert_eq!(again, message);
    if let Message::Chunk(chunk) = message {
        let mut reassembler = Reassembler::default();
        let _ = reassembler.push(chunk);
    }
});
