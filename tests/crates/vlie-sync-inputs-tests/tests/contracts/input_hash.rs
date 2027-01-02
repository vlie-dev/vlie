// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::io::{self, Read};
    use vlie_sync_inputs::input_hash::digest;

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
        assert_eq!(input.largest_request, 8_192);
        let whole = xxhash_rust::xxh3::xxh3_64(&vec![b'a'; size]);
        assert_eq!(streamed, format!("{whole:016x}"));
    }
}

#[test]
fn digest_retries_interrupted_reads_and_propagates_other_errors() {
    use std::io::ErrorKind;
    use vlie_sync_inputs::input_hash::digest;
    use vlie_test_mocks::reader::{ReadStep, ScriptedReader};
    let reader = ScriptedReader::new([
        ReadStep::Error(ErrorKind::Interrupted),
        ReadStep::Bytes(vec![0xff, 0]),
        ReadStep::Error(ErrorKind::Interrupted),
        ReadStep::Bytes(vec![0x61]),
    ]);
    assert_eq!(
        digest(reader).unwrap(),
        format!("{:016x}", xxhash_rust::xxh3::xxh3_64(&[0xff, 0, 0x61]))
    );
    for kind in [
        ErrorKind::PermissionDenied,
        ErrorKind::UnexpectedEof,
        ErrorKind::InvalidData,
    ] {
        let reader = ScriptedReader::new([ReadStep::Bytes(vec![1]), ReadStep::Error(kind)]);
        assert_eq!(digest(reader).unwrap_err().kind(), kind);
    }
    assert_eq!(
        digest(ScriptedReader::new([])).unwrap(),
        format!("{:016x}", xxhash_rust::xxh3::xxh3_64(&[]))
    );
}
