// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fuzzes loading a Starlark file, which a repository ships: any text loads
//! as a rule file and as the plugin of an extension, or is refused, within the
//! default budget and without a panic or a stack overflow.

#![no_main]

use libfuzzer_sys::fuzz_target;
use vlie_extension_starlark::{BUNDLED, Extension, RuleModule};
use vlie_fuzz::on_analysis_stack;

fuzz_target!(|data: &[u8]| {
    on_analysis_stack(data, |bytes| {
        let Ok(text) = std::str::from_utf8(bytes) else {
            return;
        };
        if let Ok(rules) = RuleModule::load("rules.star", text) {
            let _ = rules.exported_names();
        }
        let _ = Extension::from_files(BUNDLED[0].manifest, text);
    });
});
