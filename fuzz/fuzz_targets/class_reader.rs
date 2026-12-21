// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fuzzes the class-file reader: any bytes yield a stub or an error, never a
//! panic, because the reader faces every jar on a user's classpath.

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = vlie_stubs::parse_class_from_bytes(data);
});
