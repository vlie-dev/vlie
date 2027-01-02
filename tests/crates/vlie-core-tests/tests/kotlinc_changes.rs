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

/// The release that the specification of the target versions gives each
/// change, with the newest version that lacks it.
#[test]
fn each_change_holds_from_its_own_release() {
    use KotlincChange as C;
    for (changes, before, since) in [
        (&[C::UpdateNeedsSetter][..], "2.0.0", "2.0.10"),
        (
            &[
                C::DestructuringInWhenSubject,
                C::RedundantProjectionInAnyType,
                C::SamConstructorResult,
                C::JavaScopeDefaults,
            ],
            "2.0.10",
            "2.0.20",
        ),
        (
            &[
                C::WhenOverCompoundType,
                C::InlineValueConflict,
                C::SuperCallInheritedDefault,
            ],
            "2.1.10",
            "2.1.20",
        ),
        (
            &[
                C::RepeatedSuspendInType,
                C::ReturnInInlinedDefault,
                C::CalledLocalIsRead,
                C::WhenSubjectAssignedInCondition,
                C::JakartaAnnotations,
                C::JavaNullabilityOfReturnedValue,
                C::ExplicitNullableJavaTypeArgument,
            ],
            "2.1.21",
            "2.2.0",
        ),
        (
            &[C::RedundantNullable, C::ContextSensitiveAmbiguity],
            "2.2.21",
            "2.3.0",
        ),
        (
            &[C::JavaMutabilityAnnotations, C::VertxAnnotations],
            "2.3.10",
            "2.3.20",
        ),
        (&[C::TypeParameterEquality], "2.3.21", "2.4.0"),
        (&[C::NoSamConversionToSealedJava], "2.4.20", "2.5.0"),
    ] {
        let compiler = |text: &str| KotlinCompilerVersion::of_release(text).unwrap();
        let with = |compiler| TargetVersions {
            kotlin_compiler: Some(compiler),
            ..TargetVersions::default()
        };
        for &change in changes {
            assert_eq!(change.since(), compiler(since), "{change:?}");
            assert!(!with(compiler(before)).kotlinc_has(change), "{change:?}");
            assert!(with(compiler(since)).kotlinc_has(change), "{change:?}");
            let candidate = compiler(&format!("{since}-RC"));
            assert!(!with(candidate).kotlinc_has(change), "{change:?}");
        }
    }
}

/// A compiler applies the language version of its own numbers, and one older
/// than the oldest supported one is raised to that.
#[test]
fn a_compiler_applies_its_own_language_version() {
    for (release, language) in [
        ("2.4.20", KotlinVersion::V2_4),
        ("2.5.0-RC", KotlinVersion::V2_5),
        ("2.0", KotlinVersion::V2_0),
        ("1.9.25", KotlinVersion::V2_0),
    ] {
        let compiler = KotlinCompilerVersion::of_release(release).unwrap();
        assert_eq!(compiler.language_version(), language, "{release}");
    }
}

/// A number has digits alone and fits its part.
#[test]
fn a_compiler_version_refuses_a_number_no_release_has() {
    for text in [
        ".",
        ".4",
        "2.",
        "+2.4.0",
        "2.-4",
        "256.0.0",
        "2.256.0",
        "2.4.65536",
        " 2.4",
        "2..0",
    ] {
        assert_eq!(KotlinCompilerVersion::of_release(text), None, "{text:?}");
    }
    assert_eq!(
        KotlinCompilerVersion::of_release("2.255.65535"),
        Some(KotlinCompilerVersion::new(2, 255, 65535))
    );
}
