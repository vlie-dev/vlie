// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use vlie_core::{FeatureStatus, JavaFeature, JavaVersion, KotlinVersion, TargetVersions, parse_jdk_release_feature_version};

#[test]
fn parser_reads_a_preview_feature_only_at_the_compilers_own_release() {
    let parsed = |java, java_compiler| {
        JavaFeature::SealedClasses.parsed_in(&TargetVersions {
            java: JavaVersion(java),
            java_compiler: JavaVersion(java_compiler),
            ..TargetVersions::default()
        })
    };
    // Final, preview at the compiler's release, older preview, absent.
    assert!(parsed(17, 25));
    assert!(parsed(16, 16));
    assert!(!parsed(16, 25));
    assert!(!parsed(14, 14));
}

#[test]
fn java_version_ordering() {
    assert!(JavaVersion::MIN < JavaVersion::V17);
    assert!(JavaVersion::V17 < JavaVersion::V21);
    assert!(JavaVersion::V21 < JavaVersion::LATEST);
}

#[test]
fn java_version_default_is_latest() {
    assert_eq!(JavaVersion::V26, JavaVersion(26));
    assert_eq!(JavaVersion::V27, JavaVersion(27));
    assert_eq!(JavaVersion::LATEST, JavaVersion::V27);
    assert_eq!(JavaVersion::default(), JavaVersion::V27);
}

#[test]
fn primitive_patterns_preview_window() {
    let feature = JavaFeature::PrimitivePatterns;
    assert_eq!(feature.status(JavaVersion(22)), FeatureStatus::Absent);
    for release in 23..=27 {
        assert_eq!(feature.status(JavaVersion(release)), FeatureStatus::Preview);
    }
    assert_eq!(feature.status(JavaVersion(28)), FeatureStatus::Absent);
}

#[test]
fn java_feature_parsed_in() {
    let final_17 = TargetVersions {
        java: JavaVersion::V17,
        java_compiler: JavaVersion::V25,
        ..TargetVersions::default()
    };
    assert!(JavaFeature::SealedClasses.parsed_in(&final_17));

    let forced_17 = TargetVersions {
        java_force_preview: true,
        ..final_17
    };
    assert!(JavaFeature::SealedClasses.parsed_in(&forced_17));

    let release_16_on_25 = TargetVersions {
        java: JavaVersion::V16,
        java_compiler: JavaVersion::V25,
        ..TargetVersions::default()
    };
    assert!(!JavaFeature::SealedClasses.parsed_in(&release_16_on_25));

    let preview_16_on_16 = TargetVersions {
        java: JavaVersion::V16,
        java_compiler: JavaVersion::V16,
        ..TargetVersions::default()
    };
    assert!(JavaFeature::SealedClasses.parsed_in(&preview_16_on_16));

    let absent_14_on_14 = TargetVersions {
        java: JavaVersion::V14,
        java_compiler: JavaVersion::V14,
        ..TargetVersions::default()
    };
    assert!(!JavaFeature::SealedClasses.parsed_in(&absent_14_on_14));
}

#[test]
fn kotlin_version_ordering() {
    assert!(KotlinVersion::MIN < KotlinVersion::V2_4);
    assert!(KotlinVersion::V2_4 < KotlinVersion::V2_5);
    assert_eq!(KotlinVersion::V2_5, KotlinVersion::LATEST);
}

#[test]
fn a_kotlin_version_displays_as_it_parses() {
    for text in ["2.0", "2.5"] {
        let version: KotlinVersion = text.parse().expect("a version");
        assert_eq!(version.to_string(), text);
    }
}

/// Every way of reading a declared version raises an older one to 2.0.
#[test]
fn a_kotlin_version_below_the_floor_is_the_floor() {
    for older in ["1.0", "1.4", "1.9"] {
        assert_eq!(older.parse::<KotlinVersion>(), Ok(KotlinVersion::MIN));
        assert_eq!(KotlinVersion::of_release(older), Some(KotlinVersion::MIN));
        assert_eq!(
            KotlinVersion::from_compiler_args(&["-language-version", older]),
            Some(KotlinVersion::MIN)
        );
    }
    assert_eq!(KotlinVersion::new(0, 9), KotlinVersion::MIN);
}

#[test]
fn kotlin_version_default_is_latest() {
    assert_eq!(KotlinVersion::default(), KotlinVersion::LATEST);
}

#[test]
fn kotlin_version_parses_major_minor() {
    assert_eq!("2.0".parse::<KotlinVersion>(), Ok(KotlinVersion::new(2, 0)));
    assert_eq!("2.3".parse::<KotlinVersion>(), Ok(KotlinVersion::V2_3));
}

#[test]
fn kotlin_version_rejects_malformed_input() {
    assert!("2".parse::<KotlinVersion>().is_err());
    assert!("2.x".parse::<KotlinVersion>().is_err());
    assert!("".parse::<KotlinVersion>().is_err());
    assert!("2.0.1".parse::<KotlinVersion>().is_err());
}

#[test]
fn target_versions_default() {
    let versions = TargetVersions::default();
    assert_eq!(versions.java, JavaVersion::V27);
    assert_eq!(versions.java_compiler, JavaVersion::V27);
    assert_eq!(versions.max_class_major(), 71);
    assert_eq!(versions.kotlin, KotlinVersion::LATEST);
    assert!(!versions.kotlin_feature_enabled("ForbidParenthesizedLhsInAssignments"));
}

#[test]
fn a_kotlin_release_gives_its_language_version() {
    assert_eq!(
        KotlinVersion::of_release("2.1.20"),
        Some(KotlinVersion::new(2, 1))
    );
    assert_eq!(
        KotlinVersion::of_release("2.3.0-RC"),
        Some(KotlinVersion::V2_3)
    );
    assert_eq!(
        KotlinVersion::of_release("2.0"),
        Some(KotlinVersion::new(2, 0))
    );
    assert_eq!(KotlinVersion::of_release("2"), None);
    assert_eq!(KotlinVersion::of_release("latest"), None);
    for invalid in ["1-9", "2.4.", "2.4.bad", "2.4.0.1"] {
        assert_eq!(KotlinVersion::of_release(invalid), None, "{invalid}");
    }
}

#[test]
fn compiler_arguments_select_kotlin_language_version() {
    assert_eq!(
        KotlinVersion::from_compiler_args(&["-language-version", "2.3"]),
        Some(KotlinVersion::V2_3)
    );
    assert_eq!(
        KotlinVersion::from_compiler_args(&[
            "-language-version=2.3",
            "-language-version",
            "2.1.20"
        ]),
        Some(KotlinVersion::new(2, 1))
    );
    assert_eq!(
        KotlinVersion::from_compiler_args(&[
            "-XXLanguage:+ForbidParenthesizedLhsInAssignments"
        ]),
        None
    );
}

/// The forms JDK vendors write in a `release` file, and the malformed
/// ones, which name no version.
#[test]
fn a_release_file_gives_its_jdk_feature_version() {
    assert_eq!(parse_jdk_release_feature_version(""), None);
    for (line, feature) in [
        ("JAVA_VERSION=\"21\"", Some(21)),
        ("JAVA_VERSION=\"21.0.13.1\"", Some(21)),
        ("JAVA_VERSION=\"26-ea\"", Some(26)),
        ("JAVA_VERSION=\"26-ea+12\"", Some(26)),
        ("JAVA_VERSION=\"27+35\"", Some(27)),
        ("JAVA_VERSION=\"17.0.9-graal\"", Some(17)),
        ("JAVA_VERSION=\"1.8.0_402\"", Some(8)),
        ("JAVA_VERSION=\"1.8.0_402-b06\"", Some(8)),
        ("JAVA_VERSION=21", Some(21)),
        ("JAVA_VERSION=\"21\" ", Some(21)),
        ("JAVA_VERSION= \"21\"\t", Some(21)),
        ("IMPLEMENTOR=\"x\"\r\nJAVA_VERSION=\"21\"\r", Some(21)),
        ("JAVA_VERSION=\"99999999999999999999\"", None),
        ("JAVA_VERSION=\"\"", None),
        ("JAVA_VERSION=\"1.\"", None),
        ("JAVA_VERSION=\"+21\"", None),
        ("JAVA_VERSION=\"-21\"", None),
        ("JAVA_VERSION=\"twenty\"", None),
        ("JAVA_VERSION_DATE=\"2024-10-15\"", None),
        ("", None),
    ] {
        assert_eq!(
            parse_jdk_release_feature_version(&format!("{line}\n")),
            feature,
            "{line:?}"
        );
    }
}

/// The suffixes kotlinc releases carry, and numbers no release has.
#[test]
fn a_kotlin_release_suffix_leaves_its_language_version() {
    for (release, version) in [
        ("2.4.20-Beta1", Some(KotlinVersion::V2_4)),
        ("2.4.20-RC", Some(KotlinVersion::V2_4)),
        ("2.4.20-dev-1234", Some(KotlinVersion::V2_4)),
        ("2.4.21-release-301", Some(KotlinVersion::V2_4)),
        ("2.4-", None),
        ("999.0.0", None),
        ("2.4.99999999999", None),
        ("-2.4", None),
    ] {
        assert_eq!(KotlinVersion::of_release(release), version, "{release}");
    }
}

/// A version is digits; Rust's number parser also takes a sign.
#[test]
fn a_signed_kotlin_version_is_malformed() {
    for text in ["+2.1", "2.+1", "2.-1", " 2.1", "2.1 ", "256.0"] {
        assert!(text.parse::<KotlinVersion>().is_err(), "{text:?}");
    }
    for text in ["+2.1.0", "2.+1.0", "2.1.+0"] {
        assert_eq!(KotlinVersion::of_release(text), None, "{text:?}");
    }
}
