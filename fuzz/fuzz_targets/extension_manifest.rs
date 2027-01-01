// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Exercises the manifest parser and the refusal reason reported to users.

#![no_main]

use libfuzzer_sys::fuzz_target;
use vlie_extension_starlark::{Manifest, ManifestError};

fuzz_target!(|text: &str| {
    match Manifest::parse(text) {
        Ok(_) => {
            // An unknown top-level key makes even a valid manifest invalid.
            let invalid = format!("__vlie_fuzz_unknown = true\n{text}");
            assert!(matches!(
                Manifest::parse(&invalid),
                Err(ManifestError::Toml(_))
            ));
        }
        Err(error) => assert!(!error.to_string().trim().is_empty()),
    }
});
