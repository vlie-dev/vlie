// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::{JavaVersion, Language, TargetVersions};
use vlie_diagnostics::DiagnosticKind;
use vlie_name_resolution::file_import_map;
use vlie_salsa::{LanguageVersions, SourcePaths};
use vlie_source_index::{WrittenTypeName, unresolved_type_name};
use vlie_test_mocks::TestDb;

fn range(start: u32, end: u32) -> TextRange {
    TextRange::new(TextSize::from(start), TextSize::from(end))
}

/// Covers every branch of `unresolved_type_name`: empty/mismatched input,
/// Java version-restricted simple names, ambiguous member types and star
/// imports (`J06003`), source-path files without classes (`J06010`), existing
/// packages and the `java` exemption (`J06007`), and missing qualifier
/// packages (`J06001`) with and without dot offsets.
#[test]
fn unresolved_type_name_classifies_simple_and_qualified_diagnostics() {
    let mut db = TestDb::new();
    let (user_file, user_id) = db.add_file_at(
        "/src/app/User.java",
        "package app;\nimport alpha.*;\nimport beta.*;\nclass User {}\n",
        Language::Java,
    );
    // Two star-imported packages both declaring `Dup` (triggers J06003).
    db.add_file_at(
        "/src/alpha/Dup.java",
        "package alpha; public class Dup {}",
        Language::Java,
    );
    db.add_file_at(
        "/src/beta/Dup.java",
        "package beta; public class Dup {}",
        Language::Java,
    );
    // Workspace package declaring an unrelated class (makes `existing.pkg` exist).
    db.add_file_at(
        "/src/existing/pkg/Present.java",
        "package existing.pkg; public class Present {}",
        Language::Java,
    );
    // Source-path files:
    // 1. `/sp/app/MissingHere.java` declares `Other`, not `app.MissingHere`.
    let (_, sp_same_pkg) = db.add_file_at(
        "/sp/app/MissingHere.java",
        "package app; class Other {}",
        Language::Java,
    );
    // 2. `/sp/alpha/StarWrong.java` declares `SomethingElse`, not `alpha.StarWrong`.
    let (_, sp_star_pkg) = db.add_file_at(
        "/sp/alpha/StarWrong.java",
        "package alpha; class SomethingElse {}",
        Language::Java,
    );
    // 3. `/sp/spkg/OnlyFile.java` makes package `spkg` exist on the source path.
    let (_, sp_pkg_only) = db.add_file_at(
        "/sp/spkg/OnlyFile.java",
        "package spkg; class OnlyFile {}",
        Language::Java,
    );
    db.seal_workspace();

    let sp = SourcePaths::new(
        db.db(),
        BTreeMap::new(),
        Some(vec![SmolStr::new("/sp")]),
        BTreeSet::from([sp_same_pkg, sp_star_pkg, sp_pkg_only]),
    );
    db.db_mut().set_source_paths(sp);

    // Pin Java 17 so `var`, `yield`, `record`, `sealed`, `permits` are restricted.
    let versions_17 = LanguageVersions::builder(
        BTreeMap::new(),
        TargetVersions {
            java: JavaVersion(17),
            ..TargetVersions::default()
        },
    )
    .new(db.db());
    db.db_mut().set_language_versions(versions_17);

    let map = file_import_map(db.db(), user_file);

    // 1. Empty names or missing segment range -> None.
    assert!(
        unresolved_type_name(
            db.db(),
            &map,
            WrittenTypeName {
                names: &[],
                segments: &[],
                dots: &[],
            },
            false,
        )
        .is_none()
    );
    assert!(
        unresolved_type_name(
            db.db(),
            &map,
            WrittenTypeName {
                names: &["a", "B"],
                segments: &[range(0, 1)],
                dots: &[],
            },
            false,
        )
        .is_none()
    );

    // 2. Simple restricted type names at Java 17 return None (parser owns J01087).
    for restricted in ["var", "yield", "record", "sealed", "permits"] {
        assert!(
            unresolved_type_name(
                db.db(),
                &map,
                WrittenTypeName {
                    names: &[restricted],
                    segments: &[range(10, 15)],
                    dots: &[],
                },
                false,
            )
            .is_none(),
            "{restricted} must be skipped at Java 17"
        );
    }

    // 3. Simple name with `ambiguous_member_type == true` -> J06003.
    let ambig_member = unresolved_type_name(
        db.db(),
        &map,
        WrittenTypeName {
            names: &["Inner"],
            segments: &[range(20, 25)],
            dots: &[],
        },
        true,
    )
    .unwrap();
    assert_eq!(ambig_member.kind, DiagnosticKind::AmbiguousReference);
    assert_eq!(ambig_member.range, range(20, 25));

    // 4. Simple name matching two on-demand imports (`alpha.Dup` and `beta.Dup`) -> J06003.
    let ambig_star = unresolved_type_name(
        db.db(),
        &map,
        WrittenTypeName {
            names: &["Dup"],
            segments: &[range(30, 33)],
            dots: &[],
        },
        false,
    )
    .unwrap();
    assert_eq!(ambig_star.kind, DiagnosticKind::AmbiguousReference);
    assert_eq!(ambig_star.range, range(30, 33));

    // 5. Simple name matching source-path file without class (same package) -> J06010.
    let sp_same = unresolved_type_name(
        db.db(),
        &map,
        WrittenTypeName {
            names: &["MissingHere"],
            segments: &[range(40, 51)],
            dots: &[],
        },
        false,
    )
    .unwrap();
    assert_eq!(sp_same.kind, DiagnosticKind::SourceFileWithoutClass);
    assert_eq!(sp_same.range, range(40, 51));
    assert_eq!(
        sp_same.args.as_ref(),
        &[
            SmolStr::new("app.MissingHere"),
            SmolStr::new("MissingHere.java")
        ]
    );

    // 6. Simple name matching source-path file without class (via star import) -> J06010.
    let sp_star = unresolved_type_name(
        db.db(),
        &map,
        WrittenTypeName {
            names: &["StarWrong"],
            segments: &[range(55, 64)],
            dots: &[],
        },
        false,
    )
    .unwrap();
    assert_eq!(sp_star.kind, DiagnosticKind::SourceFileWithoutClass);
    assert_eq!(
        sp_star.args.as_ref(),
        &[
            SmolStr::new("alpha.StarWrong"),
            SmolStr::new("StarWrong.java")
        ]
    );

    // 7. Simple name fallback -> J06007.
    let simple_missing = unresolved_type_name(
        db.db(),
        &map,
        WrittenTypeName {
            names: &["TotallyUnknown"],
            segments: &[range(70, 84)],
            dots: &[],
        },
        false,
    )
    .unwrap();
    assert_eq!(simple_missing.kind, DiagnosticKind::UnresolvedTypeRef);
    assert_eq!(simple_missing.range, range(70, 84));
    assert_eq!(
        simple_missing.args.as_ref(),
        &[SmolStr::new("TotallyUnknown")]
    );

    // 8. Qualified name matching source-path file without class -> J06010 at dot.
    let qual_sp = unresolved_type_name(
        db.db(),
        &map,
        WrittenTypeName {
            names: &["app", "MissingHere"],
            segments: &[range(100, 103), range(104, 115)],
            dots: &[TextSize::from(103)],
        },
        false,
    )
    .unwrap();
    assert_eq!(qual_sp.kind, DiagnosticKind::SourceFileWithoutClass);
    assert_eq!(qual_sp.range, range(104, 115));
    assert_eq!(qual_sp.reported_at(), TextSize::from(103));
    assert_eq!(
        qual_sp.args.as_ref(),
        &[
            SmolStr::new("app.MissingHere"),
            SmolStr::new("MissingHere.java")
        ]
    );

    // 9. Qualified name with `java` as last qualifier segment -> J06007 (never J06001).
    for (names, segs, dots) in [
        (
            &["java", "NoSuch"][..],
            &[range(0, 4), range(5, 11)][..],
            &[TextSize::from(4)][..],
        ),
        (
            &["foo", "java", "NoSuch"][..],
            &[range(0, 3), range(4, 8), range(9, 15)][..],
            &[TextSize::from(3), TextSize::from(8)][..],
        ),
    ] {
        let diag = unresolved_type_name(
            db.db(),
            &map,
            WrittenTypeName {
                names,
                segments: segs,
                dots,
            },
            false,
        )
        .unwrap();
        assert_eq!(diag.kind, DiagnosticKind::UnresolvedTypeRef);
        assert_eq!(diag.args.as_ref(), &[SmolStr::new("NoSuch")]);
        assert_eq!(diag.reported_at(), *dots.last().unwrap());
    }

    // 10. Qualified name whose package exists in workspace -> J06007.
    let ws_pkg = unresolved_type_name(
        db.db(),
        &map,
        WrittenTypeName {
            names: &["existing", "pkg", "Absent"],
            segments: &[range(0, 8), range(9, 12), range(13, 19)],
            dots: &[TextSize::from(8), TextSize::from(12)],
        },
        false,
    )
    .unwrap();
    assert_eq!(ws_pkg.kind, DiagnosticKind::UnresolvedTypeRef);
    assert_eq!(ws_pkg.range, range(13, 19));
    assert_eq!(ws_pkg.reported_at(), TextSize::from(12));

    // 11. Qualified name whose package exists on source path -> J06007.
    let sp_pkg = unresolved_type_name(
        db.db(),
        &map,
        WrittenTypeName {
            names: &["spkg", "Absent"],
            segments: &[range(0, 4), range(5, 11)],
            dots: &[TextSize::from(4)],
        },
        false,
    )
    .unwrap();
    assert_eq!(sp_pkg.kind, DiagnosticKind::UnresolvedTypeRef);
    assert_eq!(sp_pkg.range, range(5, 11));

    // 12. Qualified name whose package does not exist -> J06001 covering qualifier.
    let missing_pkg = unresolved_type_name(
        db.db(),
        &map,
        WrittenTypeName {
            names: &["no", "such", "Type"],
            segments: &[range(10, 12), range(13, 17), range(18, 22)],
            dots: &[TextSize::from(12), TextSize::from(17)],
        },
        false,
    )
    .unwrap();
    assert_eq!(missing_pkg.kind, DiagnosticKind::UnresolvedQualifierSegment);
    assert_eq!(missing_pkg.range, range(10, 17));
    assert_eq!(missing_pkg.reported_at(), TextSize::from(17));
    assert_eq!(missing_pkg.args.as_ref(), &[SmolStr::new("no.such")]);

    // 13. Qualified name without `dots` leaves `reported_at` as `None`.
    let no_dots = unresolved_type_name(
        db.db(),
        &map,
        WrittenTypeName {
            names: &["no", "such", "Type"],
            segments: &[range(10, 12), range(13, 17), range(18, 22)],
            dots: &[],
        },
        false,
    )
    .unwrap();
    assert_eq!(no_dots.kind, DiagnosticKind::UnresolvedQualifierSegment);
    assert_eq!(no_dots.reported_at(), TextSize::from(10));
    drop(map);

    // 14. At Java 8, `var` is NOT a restricted type name, so it reports J06007.
    let mut overrides = BTreeMap::new();
    overrides.insert(
        user_id,
        TargetVersions {
            java: JavaVersion(8),
            ..TargetVersions::default()
        },
    );
    let versions_8 = LanguageVersions::builder(overrides, TargetVersions::default()).new(db.db());
    db.db_mut().set_language_versions(versions_8);
    let map8 = file_import_map(db.db(), user_file);
    let var_j8 = unresolved_type_name(
        db.db(),
        &map8,
        WrittenTypeName {
            names: &["var"],
            segments: &[range(0, 3)],
            dots: &[],
        },
        false,
    )
    .unwrap();
    assert_eq!(var_j8.kind, DiagnosticKind::UnresolvedTypeRef);
    assert_eq!(var_j8.args.as_ref(), &[SmolStr::new("var")]);
}

/// Verifies every Java language-version boundary for restricted simple type
/// names (`var` at 10, `yield` at 14, `record` at 16, `sealed`/`permits` at 17)
/// and confirms qualified names ending in restricted names are never skipped.
#[test]
fn unresolved_type_name_tracks_java_restricted_type_name_versions() {
    let mut db = TestDb::new();
    let (file, file_id) = db.add_file_at("/src/Check.java", "class Check {}", Language::Java);
    db.seal_workspace();

    let cases: &[(u8, &[&str], &[&str])] = &[
        (8, &[], &["var", "yield", "record", "sealed", "permits"]),
        (10, &["var"], &["yield", "record", "sealed", "permits"]),
        (14, &["var", "yield"], &["record", "sealed", "permits"]),
        (16, &["var", "yield", "record"], &["sealed", "permits"]),
        (17, &["var", "yield", "record", "sealed", "permits"], &[]),
    ];

    for &(version, restricted, allowed) in cases {
        let mut overrides = BTreeMap::new();
        overrides.insert(
            file_id,
            TargetVersions {
                java: JavaVersion(version),
                ..TargetVersions::default()
            },
        );
        let versions = LanguageVersions::builder(overrides, TargetVersions::default()).new(db.db());
        db.db_mut().set_language_versions(versions);
        let map = file_import_map(db.db(), file);

        for &name in restricted {
            assert!(
                unresolved_type_name(
                    db.db(),
                    &map,
                    WrittenTypeName {
                        names: &[name],
                        segments: &[range(0, name.len() as u32)],
                        dots: &[],
                    },
                    false,
                )
                .is_none(),
                "Java {version} should skip restricted simple name `{name}`"
            );
        }
        for &name in allowed {
            let diag = unresolved_type_name(
                db.db(),
                &map,
                WrittenTypeName {
                    names: &[name],
                    segments: &[range(0, name.len() as u32)],
                    dots: &[],
                },
                false,
            )
            .expect("unrestricted name must emit J06007");
            assert_eq!(
                diag.kind,
                DiagnosticKind::UnresolvedTypeRef,
                "Java {version} name `{name}`"
            );
        }

        // Qualified `no.such.var` is never suppressed as a restricted simple name.
        let qualified = unresolved_type_name(
            db.db(),
            &map,
            WrittenTypeName {
                names: &["no", "such", "var"],
                segments: &[range(0, 2), range(3, 7), range(8, 11)],
                dots: &[TextSize::from(2), TextSize::from(7)],
            },
            false,
        )
        .expect("qualified name ending in restricted identifier still reports");
        assert_eq!(qualified.kind, DiagnosticKind::UnresolvedQualifierSegment);
    }
}
