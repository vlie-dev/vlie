// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use proptest::prelude::*;

use std::ffi::{OsStr, OsString};
use serde::{Deserialize, Serialize};
use vlie::daemon::os_text::{Text, list, one, pairs};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Strings {
    #[serde(with = "one")]
    one: OsString,
    #[serde(with = "list")]
    list: Vec<OsString>,
    #[serde(with = "pairs")]
    pairs: Vec<(OsString, OsString)>,
}

fn round_trip(value: OsString) {
    let strings = Strings {
        one: value.clone(),
        list: vec![value.clone()],
        pairs: vec![(value.clone(), value)],
    };
    let bytes = postcard::to_allocvec(&strings).unwrap();
    assert_eq!(postcard::from_bytes::<Strings>(&bytes).unwrap(), strings);
}

/// REQ-6222: Unicode has one form on the wire, whatever the platform: the
/// first variant, a length and UTF-8 bytes.
#[test]
fn unicode_travels_as_text_on_every_platform() {
    let wire = [0, 2, 0xc3, 0xa9];
    let bytes = postcard::to_allocvec(&Text::of(OsStr::new("é"))).unwrap();
    assert_eq!(bytes, wire);
    let read: Text = postcard::from_bytes(&wire).unwrap();
    assert_eq!(read.into_string().unwrap(), "é");
    round_trip("é".into());
}

/// REQ-6222: a string that isn't Unicode keeps its bytes or code units
/// between peers of one platform, and the other kind refuses it.
#[test]
fn what_is_not_unicode_stays_on_its_platform() {
    #[cfg(unix)]
    let (native, foreign) = (
        std::os::unix::ffi::OsStringExt::from_vec(vec![b'a', 0xff]),
        Text::Windows(vec![0xd800]),
    );
    #[cfg(windows)]
    let (native, foreign) = (
        std::os::windows::ffi::OsStringExt::from_wide(&[0x61, 0xd800]),
        Text::Unix(vec![0xff]),
    );
    round_trip(native);
    assert!(foreign.into_string().is_err());
}

proptest! {
    #[test]
    fn os_text_round_trips_unicode_and_platform_strings(
        unicode in ".*",
        raw_bytes in proptest::collection::vec(any::<u8>(), 0..64),
    ) {
        round_trip(OsString::from(unicode));
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt as _;
            round_trip(OsString::from_vec(raw_bytes));
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStringExt as _;
            let units: Vec<u16> = raw_bytes.into_iter().map(u16::from).collect();
            round_trip(OsString::from_wide(&units));
        }
    }
}
