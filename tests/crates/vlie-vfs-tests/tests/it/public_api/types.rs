// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use vlie_vfs::FileLanguage;

#[test]
fn extensions_select_the_language_by_exact_spelling() {
    for (extension, expected) in [
        ("java", FileLanguage::Java),
        ("kt", FileLanguage::Kotlin),
        ("kts", FileLanguage::KotlinScript),
        ("groovy", FileLanguage::Groovy),
        ("gradle", FileLanguage::Groovy),
        ("unknown", FileLanguage::Unknown),
        ("JAVA", FileLanguage::Unknown),
        ("KT", FileLanguage::Unknown),
        ("java.bak", FileLanguage::Unknown),
        ("", FileLanguage::Unknown),
        (".java", FileLanguage::Unknown),
    ] {
        assert_eq!(
            FileLanguage::from_extension(extension),
            expected,
            "{extension:?}"
        );
    }
}

#[test]
fn path_language_uses_only_the_final_extension() {
    for (path, expected) in [
        ("src.kt/A.java", FileLanguage::Java),
        ("src.java/A.kt", FileLanguage::Kotlin),
        ("build.gradle.kts", FileLanguage::KotlinScript),
        ("build.gradle", FileLanguage::Groovy),
        ("A.java.bak", FileLanguage::Unknown),
        ("src.java/A", FileLanguage::Unknown),
        (".java", FileLanguage::Unknown),
        ("A.", FileLanguage::Unknown),
    ] {
        assert_eq!(
            FileLanguage::from_path(Path::new(path)),
            expected,
            "{path:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn non_utf8_extensions_are_unknown_but_non_utf8_stems_are_allowed() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    assert_eq!(
        FileLanguage::from_path(Path::new(OsStr::from_bytes(b"A.\xff"))),
        FileLanguage::Unknown
    );
    assert_eq!(
        FileLanguage::from_path(Path::new(OsStr::from_bytes(b"\xff.kt"))),
        FileLanguage::Kotlin
    );
}
