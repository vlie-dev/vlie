// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use vlie_core::{KotlinCompilerVersion, KotlinVersion, KotlincChange, TargetVersions};

#[test]
fn a_compiler_version_reads_what_a_build_states() {
    let version = |text| KotlinCompilerVersion::of_release(text);
    assert_eq!(
        version("2.4.20"),
        Some(KotlinCompilerVersion::new(2, 4, 20))
    );
    assert_eq!(version("2.0"), Some(KotlinCompilerVersion::new(2, 0, 0)));
    assert_eq!(version("2.4.21-release-301"), version("2.4.21"));
    assert_eq!(
        version("1.9.25"),
        Some(KotlinCompilerVersion::new(1, 9, 25))
    );
    assert_eq!(version("2.4.21-release"), version("2.4.21"));
    assert_eq!(version("2.4.21-301"), version("2.4.21"));
    assert!(version("2.4.21-releaseCandidate") < version("2.4.21"));
    for text in [
        "", "2", "2.x", "2.4.", "2.4.bad", "2.4.0.1", "2.4.20-", "latest",
    ] {
        assert_eq!(version(text), None, "{text}");
    }
}

#[test]
fn a_pre_release_comes_before_its_release() {
    let version = |text| KotlinCompilerVersion::of_release(text).unwrap();
    assert!(version("2.3.21") < version("2.4.0-RC"));
    assert!(version("2.4.0-RC") < version("2.4.0"));
    assert!(version("2.4.0") < version("2.4.10-Beta1"));
    assert!(version("2.4.9") < version("2.4.10"));
}

#[test]
fn a_change_holds_from_its_release_on() {
    let has = |compiler: Option<&str>, language, change| {
        TargetVersions {
            kotlin: language,
            kotlin_compiler: compiler.map(|c| KotlinCompilerVersion::of_release(c).unwrap()),
            ..TargetVersions::default()
        }
        .kotlinc_has(change)
    };
    let change = KotlincChange::SuperCallInheritedDefault;
    for (compiler, expected) in [
        (Some("2.1.10"), false),
        (Some("2.1.20-RC"), false),
        (Some("2.1.20"), true),
        (Some("2.5.0"), true),
        (None, true),
    ] {
        assert_eq!(
            has(compiler, KotlinVersion::V2_1, change),
            expected,
            "{compiler:?}"
        );
    }
}

#[test]
fn an_unknown_compiler_accepts_the_language_version() {
    // Release 2.5.0 refuses the language versions before 2.2, so no
    // compiler of such code has a change of that release.
    for (language, expected) in [
        (KotlinVersion::V2_0, false),
        (KotlinVersion::V2_1, false),
        (KotlinVersion::V2_2, true),
        (KotlinVersion::V2_5, true),
    ] {
        let versions = TargetVersions {
            kotlin: language,
            kotlin_compiler: None,
            ..TargetVersions::default()
        };
        assert_eq!(
            versions.kotlinc_has(KotlincChange::NoSamConversionToSealedJava),
            expected,
            "{language}"
        );
        assert!(versions.kotlinc_has(KotlincChange::TypeParameterEquality));
    }
}
