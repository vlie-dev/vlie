// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The memory a frame decoder holds, which only the allocator sees. The global allocator is that
//! of a whole binary, so these tests have one of their own. It counts for each thread apart, as
//! each test runs on its own.

use vlie_test_support as _;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use vlie_ipc::jsonrpc::{Frame, FrameDecoder, FrameError, MAX_BODY, encode};

/// The most an idle decoder keeps.
const RETAINED: isize = 64 * 1024;

thread_local! {
    /// Bytes that this thread allocated and freed, one less the other.
    static HELD: Cell<isize> = const { Cell::new(0) };
    /// The most that `HELD` was.
    static PEAK: Cell<isize> = const { Cell::new(0) };
    /// Blocks that this thread allocated or resized.
    static REQUESTS: Cell<usize> = const { Cell::new(0) };
}

/// Counts a block that took `new` bytes in place of `old`.
fn count(old: usize, new: usize) {
    let held = HELD.get() + new.cast_signed() - old.cast_signed();
    HELD.set(held);
    PEAK.set(PEAK.get().max(held));
    REQUESTS.set(REQUESTS.get() + 1);
}

struct Counting;

// SAFETY: every method forwards to the system's allocator with what it was given, and only counts
// beside that. The counters allocate nothing.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(0, layout.size());
        // SAFETY: the caller upholds the contract for `layout`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        HELD.set(HELD.get() - layout.size().cast_signed());
        // SAFETY: the caller got `block` from `alloc` with `layout`.
        unsafe { System.dealloc(block, layout) }
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(layout.size(), size);
        // SAFETY: the caller upholds the contract for all three.
        unsafe { System.realloc(block, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// What a thread allocates from here on.
struct Usage {
    held: isize,
    requests: usize,
}

impl Usage {
    fn start() -> Self {
        PEAK.set(HELD.get());
        Self {
            held: HELD.get(),
            requests: REQUESTS.get(),
        }
    }

    fn held(&self) -> isize {
        HELD.get() - self.held
    }

    fn peak(&self) -> isize {
        PEAK.get() - self.held
    }

    fn requests(&self) -> usize {
        REQUESTS.get() - self.requests
    }
}

/// Takes the next frame and frees it, so that the decoder's memory is all that is held.
fn takes(decoder: &mut FrameDecoder, body: &[u8]) -> bool {
    let frame = decoder.next_frame().unwrap();
    frame.is_some_and(|Frame { body: taken, utf8 }| taken == body && utf8)
}

/// The declared length alone reserves nothing, so a peer pays for memory with the bytes it sends.
#[test]
fn a_declared_length_allocates_nothing_ahead_of_the_body() {
    let header = format!("Content-Length: {MAX_BODY}\r\n\r\n");
    let usage = Usage::start();
    let mut decoder = FrameDecoder::default();
    decoder.push(header.as_bytes());
    assert_eq!(decoder.next_frame(), Ok(None));
    decoder.push(b"{");
    assert_eq!(decoder.next_frame(), Ok(None));
    let peak = usage.peak();
    assert!((1..1024).contains(&peak), "{peak}");
    assert_eq!(decoder.finish(), Err(FrameError::Truncated));
}

/// The buffer stays within twice what arrived and within the message, and goes once that is taken.
#[test]
fn a_buffer_is_no_larger_than_its_message_and_is_released_after_it() {
    let body = vec![b'x'; 100_000];
    let message = encode(&body);
    let header = message.len() - body.len();
    let usage = Usage::start();
    let mut decoder = FrameDecoder::default();
    let mut arrived = 0;
    let mut taken = false;
    for chunk in message.chunks(4096) {
        assert!(!taken);
        decoder.push(chunk);
        arrived += chunk.len();
        let held = usage.held().cast_unsigned();
        assert!(held + header >= arrived, "{held} for {arrived}");
        let most = message.len().min(2 * arrived);
        assert!(held <= most, "{held} for {arrived}");
        taken = takes(&mut decoder, &body);
    }
    assert!(taken);
    assert!(usage.held() > RETAINED);
    assert_eq!(decoder.next_frame(), Ok(None));
    assert!(usage.held() <= RETAINED, "{}", usage.held());
    drop(decoder);
    assert_eq!(usage.held(), 0);
}

/// Each growth copies what the buffer holds, so the number of growths must stay small against the
/// number of chunks, also when a reader holds back what follows the message it waits for.
#[test]
fn a_buffer_that_isnt_read_grows_by_doubling() {
    for declared in [&b""[..], b"Content-Length: 10\r\n\r\n"] {
        let usage = Usage::start();
        let mut decoder = FrameDecoder::default();
        decoder.push(declared);
        assert_eq!(decoder.next_frame(), Ok(None));
        for _ in 0..20_000 {
            decoder.push(b"0123456789");
        }
        let (held, requests) = (usage.held(), usage.requests());
        let state = String::from_utf8_lossy(declared);
        assert!((200_000..=400_000).contains(&held), "{state:?}: {held}");
        assert!(requests < 30, "{state:?}: {requests}");
    }
}

/// Moving the rest to the front after each message would take time quadratic in the messages of
/// one chunk. The rest moves, and the memory goes, once no whole message is left.
#[test]
fn the_rest_moves_to_the_front_once_for_all_messages_before_it() {
    let body = vec![b'x'; 40 * 1024];
    let message = encode(&body);
    let partial = 7;
    for rest in [
        &message[..partial],
        &message[..message.len() - body.len() + partial],
    ] {
        let chunk = [message.repeat(4), rest.to_vec()].concat();
        let usage = Usage::start();
        let mut decoder = FrameDecoder::default();
        decoder.push(&chunk);
        let full = usage.held();
        assert!(full.cast_unsigned() >= chunk.len());
        for left in (0..4).rev() {
            assert!(takes(&mut decoder, &body), "{left} messages left");
            assert_eq!(decoder.buffered(), left * message.len() + rest.len());
            assert_eq!(usage.held(), full, "{left} messages left");
        }
        assert_eq!(decoder.next_frame(), Ok(None));
        assert_eq!(decoder.buffered(), partial);
        assert!(usage.held() <= RETAINED, "{}", usage.held());
        decoder.push(&message[rest.len()..]);
        assert!(takes(&mut decoder, &body));
        assert_eq!(decoder.finish(), Ok(()));
    }
}
