// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use vlie_core::{
    FeatureStatus, JAVA_FEATURES, JavaFeature, JavaVersion, KotlinFeatures, KotlinVersion,
    TargetVersions, parse_jdk_release_feature_version,
};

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
        KotlinVersion::from_compiler_args(&["-XXLanguage:+ForbidParenthesizedLhsInAssignments"]),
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

/// JLS 3.9 gives each restricted type identifier the release that restricted
/// it. A modifier that is contextual, such as `non-sealed`, names no type.
#[test]
fn a_type_name_is_restricted_from_its_release() {
    for (name, release) in [
        ("var", 10),
        ("yield", 14),
        ("record", 16),
        ("sealed", 17),
        ("permits", 17),
    ] {
        assert!(
            !JavaVersion(release - 1).restricts_type_name(name),
            "{name}"
        );
        assert!(JavaVersion(release).restricts_type_name(name), "{name}");
        assert!(JavaVersion::LATEST.restricts_type_name(name), "{name}");
    }
    for name in ["", "Var", "vars", "when", "module", "String", "non-sealed"] {
        assert!(!JavaVersion::LATEST.restricts_type_name(name), "{name:?}");
    }
}

/// The previews of a feature end where it becomes final, without a gap.
#[test]
fn every_feature_is_a_preview_up_to_its_release() {
    for row in JAVA_FEATURES {
        let mut statuses = (JavaVersion::MIN.0..=JavaVersion::LATEST.0)
            .map(|release| row.feature.status(JavaVersion(release)))
            .collect::<Vec<_>>();
        // Absent, then preview, then final.
        let order = |status: &FeatureStatus| match status {
            FeatureStatus::Absent => 0,
            FeatureStatus::Preview => 1,
            FeatureStatus::Final => 2,
        };
        assert!(statuses.is_sorted_by_key(order), "{row:?}");
        statuses.retain(|status| *status == FeatureStatus::Preview);
        assert_eq!(statuses.len(), row.preview.len(), "{row:?}");
        assert_eq!(row.feature.row(), row);
        assert!(!row.name.is_empty());
    }
}

/// The releases of `com.sun.tools.javac.code.Source.Feature` and of the
/// enhancement proposals.
#[test]
fn a_feature_is_final_from_the_release_that_finalized_it() {
    use JavaFeature as F;
    for (feature, release) in [
        (F::PrivateInterfaceMethods, 9),
        (F::PrivateSafeVarargs, 9),
        (F::DiamondWithAnonymousClass, 9),
        (F::TryResourceVariables, 9),
        (F::Modules, 9),
        (F::ImportDeprecationElided, 9),
        (F::VarLambdaParameters, 11),
        (F::SwitchMultipleCaseLabels, 14),
        (F::SwitchRules, 14),
        (F::LocalTypeDeclarations, 16),
        (F::StaticMembersOfInnerClasses, 16),
        (F::ReifiableTypesInstanceof, 16),
        (F::RecordPatterns, 21),
        (F::CaseNull, 21),
        (F::UnconditionalInstanceofPattern, 21),
        (F::UnnamedVariables, 22),
        (F::ModuleImports, 25),
        (F::CompactSourceFiles, 25),
        (F::FlexibleConstructorBodies, 25),
        (F::JavaBaseTransitive, 25),
    ] {
        let final_in = |release| feature.status(JavaVersion(release)) == FeatureStatus::Final;
        assert!(!final_in(release - 1), "{feature:?}");
        assert!(final_in(release), "{feature:?}");
    }
}

/// `-XDforcePreview` makes a final feature a preview, which `--enable-preview`
/// allows, and never brings one the release lacks.
#[test]
fn a_forced_preview_is_allowed_with_preview_on() {
    use FeatureStatus::{Absent, Final, Preview};
    for (java, force, preview, status, allowed) in [
        (21, false, false, Final, true),
        (21, false, true, Final, true),
        (21, true, false, Preview, false),
        (21, true, true, Preview, true),
        (20, false, true, Preview, false),
        (20, true, true, Preview, false),
        (16, true, true, Absent, false),
    ] {
        let versions = TargetVersions {
            java: JavaVersion(java),
            java_force_preview: force,
            java_preview: preview,
            ..TargetVersions::default()
        };
        let case = format!("{java}, forced {force}, enabled {preview}");
        let feature = JavaFeature::PatternMatchingSwitch;
        assert_eq!(feature.status_in(&versions), status, "{case}");
        assert_eq!(feature.allowed_in(&versions), allowed, "{case}");
    }
}

/// A compilation asks for a feature at its own language version and its own
/// switches.
#[test]
fn a_kotlin_feature_follows_the_versions_of_the_compilation() {
    let with = |kotlin, arguments: &[&str]| TargetVersions {
        kotlin,
        kotlin_features: KotlinFeatures::from_compiler_args(arguments),
        ..TargetVersions::default()
    };
    let enabled = |versions: TargetVersions| versions.kotlin_feature_enabled("WhenGuards");
    assert!(!enabled(with(KotlinVersion::V2_1, &[])));
    assert!(enabled(with(KotlinVersion::V2_2, &[])));
    assert!(enabled(with(KotlinVersion::V2_1, &["-Xwhen-guards"])));
    assert!(!enabled(with(
        KotlinVersion::V2_2,
        &["-XXLanguage:-WhenGuards"]
    )));
}

/// A release writes class files of its own major version, 52 for Java 8.
#[test]
fn a_compiler_reads_the_class_files_of_its_own_release() {
    for (release, major) in [(8, 52), (17, 61), (25, 69), (255, 299)] {
        let versions = TargetVersions {
            java: JavaVersion::MIN,
            java_compiler: JavaVersion(release),
            ..TargetVersions::default()
        };
        assert_eq!(versions.max_class_major(), major, "{release}");
    }
}

#[test]
fn a_kotlin_version_has_its_numbers_and_names_what_it_refuses() {
    let version = KotlinVersion::new(2, 3);
    assert_eq!((version.major(), version.minor()), (2, 3));
    assert_eq!(
        "2.x".parse::<KotlinVersion>().unwrap_err().to_string(),
        "invalid Kotlin version \"2.x\", expected \"major.minor\" (e.g. \"2.0\")"
    );
}

/// An argument without a version, or with one that is none, leaves the last
/// valid setting in force.
#[test]
fn a_malformed_language_version_argument_is_passed_over() {
    for (arguments, version) in [
        (&["-language-version"][..], None),
        (&["-language-version="], None),
        (&["-language-version", "latest"], None),
        (&["-language-versions=2.3"], None),
        (&["2.3"], None),
        (
            &["-language-version=2.3", "-language-version", "x"],
            Some(KotlinVersion::V2_3),
        ),
        (
            &["-language-version=2.3", "-language-version"],
            Some(KotlinVersion::V2_3),
        ),
    ] {
        assert_eq!(
            KotlinVersion::from_compiler_args(arguments),
            version,
            "{arguments:?}"
        );
    }
}

/// The first entry of a release file gives the version.
#[test]
fn a_release_file_is_read_by_lines() {
    for (text, feature) in [
        ("JAVA_VERSION=\"21\"\nJAVA_VERSION=\"17\"\n", Some(21)),
        ("X=JAVA_VERSION=\"21\"\n", None),
        (" JAVA_VERSION=\"21\"\n", None),
        ("JAVA_VERSION=\"x\"\nJAVA_VERSION=\"17\"\n", None),
    ] {
        assert_eq!(parse_jdk_release_feature_version(text), feature, "{text:?}");
    }
}

/// The word after another argument is its value, and every word after `--`
/// is a source path.
#[test]
fn a_word_that_is_no_argument_selects_no_language_version() {
    for (arguments, version) in [
        (&["-module-name", "-language-version", "2.3"][..], None),
        (&["--", "-language-version", "2.3"], None),
        (
            &["-language-version=2.3", "--", "-language-version=2.1"],
            Some(KotlinVersion::V2_3),
        ),
        (
            &["-module-name", "m", "-language-version", "2.3"],
            Some(KotlinVersion::V2_3),
        ),
        // The version's own value is the next word, whatever it is.
        (&["-language-version", "-language-version=2.3"], None),
    ] {
        assert_eq!(
            KotlinVersion::from_compiler_args(arguments),
            version,
            "{arguments:?}"
        );
    }
}
