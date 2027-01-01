// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::io::{self, Read};
    use vlie_sync_inputs::input_hash::{HASH_BUFFER_BYTES, digest};

    /// Records how much each read asks for.
    struct Measured {
        left: usize,
        largest_request: usize,
    }

    impl Read for Measured {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.largest_request = self.largest_request.max(buffer.len());
            let read = self.left.min(buffer.len());
            buffer[..read].fill(b'a');
            self.left -= read;
            Ok(read)
        }
    }

    #[test]
    fn a_large_input_is_hashed_through_a_bounded_buffer() {
        let size = 4 * 1024 * 1024 + 1;
        let mut input = Measured {
            left: size,
            largest_request: 0,
        };
        let streamed = digest(&mut input).unwrap();
        assert_eq!(input.left, 0);
        assert_eq!(input.largest_request, HASH_BUFFER_BYTES);
        let whole = xxhash_rust::xxh3::xxh3_64(&vec![b'a'; size]);
        assert_eq!(streamed, format!("{whole:016x}"));
    }
}
