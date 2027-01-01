// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;

use vlied_transport::listen::{Listen, RootPolicy};

#[test]
fn listener_rejects_malformed_addresses_and_invalid_token_roots() {
    assert!(
        Listen::new(
            Some(OsStr::new("invalid-address")),
            None,
            RootPolicy::default()
        )
        .is_err()
    );
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        let address = OsStr::from_bytes(b"unix:///tmp/vlie-\xff.sock");
        let result = Listen::new(Some(address), None, RootPolicy::default());
        assert!(result.err().is_some_and(|error| error.contains("UTF-8")));
    }
    let root = tempfile::tempdir().unwrap();
    let policy = RootPolicy {
        token: vec![root.path().to_path_buf()],
        ..RootPolicy::default()
    };
    let result = Listen::new(None, None, policy);
    assert_eq!(
        result.err().as_deref(),
        Some("--token-root requires a TCP listener")
    );
}
