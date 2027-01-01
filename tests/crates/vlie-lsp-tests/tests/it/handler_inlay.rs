// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::Uri;
use vlie_core::Language;
use vlie_lsp::inlay::language_of;

#[test]
fn encoded_file_uri_uses_document_language() {
    assert_eq!(
        language_of(&Uri("file:///w/A%2Ekt".into())),
        Some(Language::Kotlin)
    );
    assert_eq!(
        language_of(&Uri("file:///w/a.kts".into())),
        Some(Language::KotlinScript)
    );
    assert_eq!(
        language_of(&Uri("file:///w/A.java".into())),
        Some(Language::Java)
    );
    assert_eq!(language_of(&Uri("file:///w/A.txt".into())), None);
    assert_eq!(language_of(&Uri("vlie-lib:///A.java".into())), None);
}
