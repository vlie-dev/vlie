// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fuzzes the class-file reader: any bytes yield a stub or an error, never a
//! panic, because the reader faces every jar on a user's classpath. A class
//! that holds Kotlin metadata has it decoded, and a `module-info.class` gives
//! its module descriptor.

#![no_main]

use libfuzzer_sys::fuzz_target;
use vlie_fuzz::on_analysis_stack;

fuzz_target!(|data: &[u8]| {
    on_analysis_stack(data, |bytes| {
        let _ = vlie_class_file::parse_class_from_bytes(bytes);
        let _ = vlie_binary_archives::module_descriptor_from_class_bytes(bytes);
    });
});
