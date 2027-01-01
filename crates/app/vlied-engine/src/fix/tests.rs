// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn offered_fix_deduplication_preserves_order_and_uses_one_lookup_per_candidate() {
    let candidate = |n: u32, title: &str| OfferedFix {
        id: format!("fix-{}", n % 32),
        title: format!("{title} {n}"),
        position: Some((1, n / 32 + 1)),
    };
    let mut offered = OfferedFixes::default();
    OFFERED_MEMBERSHIP.with(|steps| steps.set(0));
    for n in 0..128 {
        offered.push(candidate(n, "first"));
    }
    for n in (0..128).rev() {
        offered.push(candidate(n, "second"));
    }
    assert_eq!(
        offered.ordered,
        (0..128).map(|n| candidate(n, "first")).collect::<Vec<_>>()
    );
    assert_eq!(OFFERED_MEMBERSHIP.with(std::cell::Cell::get), 256);
}

#[test]
fn single_fix_refuses_capped_java_and_kotlin_analysis() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let java = format!(
        "import java.util.List;\nclass A {{ void f() {{ {} }} }}",
        "int x = ; ".repeat(vlie_parse_queries::MAX_ERRORS_PER_FILE + 1)
    );
    let kotlin = format!(
        "import kotlin.collections.List\nclass B {{ fun f() {{ {} }} }}",
        "val x = ; ".repeat(vlie_parse_queries::MAX_ERRORS_PER_FILE + 1)
    );
    assert_eq!(
        vlie_parse_queries::parse_java(&java, vlie_parse_queries::ParseMode::Full)
            .errors()
            .len(),
        vlie_parse_queries::MAX_ERRORS_PER_FILE
    );
    assert_eq!(
        vlie_parse_queries::parse_kotlin(&kotlin, vlie_parse_queries::ParseMode::Full)
            .errors()
            .len(),
        vlie_parse_queries::MAX_ERRORS_PER_FILE
    );
    for (name, source) in [("A.java", java), ("B.kt", kotlin)] {
        let path = root.join(name);
        std::fs::write(&path, &source).unwrap();
        let target = FixTarget::File(path.clone());
        let result = run_fix(
            &FixRequest {
                project_dir: root,
                config_path: None,
                cwd: root,
                target: &target,
                fix_id: "organize-imports",
                apply: false,
                allow_dirty: false,
                inject_stop: false,
            },
            &mut |_| {},
        );
        let error = result.expect_err("a capped view cannot establish a fix");
        assert_eq!(error.exit_code(), 2, "{error}");
        assert!(error.to_string().contains("capped"), "{error}");
        assert_eq!(std::fs::read_to_string(path).unwrap(), source);
    }
}

#[test]
fn applying_a_fix_preserves_the_source_root_encoding() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::create_dir(root.join(".vlie")).unwrap();
    std::fs::create_dir_all(root.join("src/dep")).unwrap();
    std::fs::create_dir_all(root.join("src/app")).unwrap();
    std::fs::write(root.join(".vlie/project.json"), serde_json::json!({"version":2,"modules":[{"id":":app","path":".","source_roots":[{"path":"src","kind":"source","language":"java"}],"dependencies":[],"compiler":{"java_compiler_args":["-encoding","ISO-8859-1"]}}]}).to_string()).unwrap();
    std::fs::write(
        root.join("src/dep/Helper.java"),
        "package dep; public class Helper {}\n",
    )
    .unwrap();
    let path = root.join("src/app/Use.java");
    let before = b"package app;\n\nclass Use {\n    Helper h; // caf\xe9\n}\n";
    std::fs::write(&path, before).unwrap();
    let target = FixTarget::Position {
        path: path.clone(),
        line: 4,
        column: 5,
    };
    let mut request = FixRequest {
        project_dir: root,
        config_path: None,
        cwd: root,
        target: &target,
        fix_id: "add-import:dep.Helper",
        apply: false,
        allow_dirty: true,
        inject_stop: false,
    };
    let preview = run_fix(&request, &mut |_| {}).unwrap();
    assert!(
        matches!(preview, FixOutcome::Preview { diff } if diff.contains("+import dep.Helper;"))
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    request.apply = true;
    assert!(matches!(
        run_fix(&request, &mut |_| {}).unwrap(),
        FixOutcome::Applied { .. }
    ));
    let after = std::fs::read(&path).unwrap();
    assert!(
        after
            .windows(b"import dep.Helper;".len())
            .any(|bytes| bytes == b"import dep.Helper;")
    );
    assert!(
        after
            .windows(b"caf\xe9".len())
            .any(|bytes| bytes == b"caf\xe9")
    );
    assert!(
        !after
            .windows(b"caf\xc3\xa9".len())
            .any(|bytes| bytes == b"caf\xc3\xa9")
    );
}

#[test]
fn parses_file_and_position_targets() {
    assert_eq!(
        parse_target("src/Main.java").unwrap(),
        FixTarget::File(PathBuf::from("src/Main.java"))
    );
    assert_eq!(
        parse_target("src/Main.java:42:15").unwrap(),
        FixTarget::Position {
            path: PathBuf::from("src/Main.java"),
            line: 42,
            column: 15,
        }
    );
    assert_eq!(
        parse_target("C:\\work\\Main.java").unwrap(),
        FixTarget::File(PathBuf::from("C:\\work\\Main.java"))
    );
    assert_eq!(
        parse_target("C:\\work\\Main.java:10:5").unwrap(),
        FixTarget::Position {
            path: PathBuf::from("C:\\work\\Main.java"),
            line: 10,
            column: 5,
        }
    );
    assert_eq!(
        parse_target("dir with space/Foo.kt:3:1").unwrap(),
        FixTarget::Position {
            path: PathBuf::from("dir with space/Foo.kt"),
            line: 3,
            column: 1,
        }
    );
}

#[test]
fn rejects_empty_or_zero_indexed_targets() {
    assert!(parse_target("").is_err());
    assert!(parse_target("Foo.java:0:1").is_err());
    assert!(parse_target("Foo.java:1:0").is_err());
}

#[test]
fn multi_view_selection_picks_most_severe_view_matching_merge_views() {
    use std::sync::Arc;
    use vlie_core::{ContentHash, Language};
    use vlie_diagnostics::DiagnosticKind;
    use vlie_salsa::Db as _;
    use vlie_vfs::FileLanguage;

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let helper_text = "package dep;\npublic class Helper {}\n";
    let use_text = "package app;\npublic class Use {\n    Helper h;\n}\n";
    let helper_id = vfs.intern_file(Path::new("/ws/dep/Helper.java"), FileLanguage::Java);
    let view_low = vfs.intern_file(Path::new("/ws/app/Use.java"), FileLanguage::Java);
    let view_high = vfs.add_view(view_low);
    let helper_sf = SourceFile::new(
        &db,
        helper_id,
        vlie_salsa::SourceText::from(helper_text),
        ContentHash::of(helper_text),
        Language::Java,
        Default::default(),
    );
    let sf_low = SourceFile::new(
        &db,
        view_low,
        vlie_salsa::SourceText::from(use_text),
        ContentHash::of(use_text),
        Language::Java,
        Default::default(),
    );
    let sf_high = SourceFile::new(
        &db,
        view_high,
        vlie_salsa::SourceText::from(use_text),
        ContentHash::of(use_text),
        Language::Java,
        Default::default(),
    );
    db.insert_file(helper_id, helper_sf);
    db.insert_file(view_low, sf_low);
    db.insert_file(view_high, sf_high);
    let ws = vlie_salsa::Workspace::new(&db, Arc::from([helper_id, view_low, view_high]));
    db.set_workspace(ws);
    let cp = vlie_salsa::ClasspathInput::new(&db, Vec::new().into());
    db.set_classpath(cp);
    let versions = vlie_salsa::LanguageVersions::new(&db, Default::default(), Default::default());
    db.set_language_versions(versions);
    db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);

    let start = use_text.find("Helper").unwrap() as u32;
    let symbol = &use_text[start as usize..start as usize + "Helper".len()];
    let range = rowan::TextRange::at(start.into(), rowan::TextSize::of(symbol));
    let diag = Diagnostic::with_args(DiagnosticKind::UnresolvedTypeRef, range, [symbol.into()]);
    let views = vec![
        AnalyzedView {
            file_id: view_low,
            sf: sf_low,
            shown: vec![(diag.clone(), Severity::Warning)],
        },
        AnalyzedView {
            file_id: view_high,
            sf: sf_high,
            shown: vec![(diag, Severity::Error)],
        },
    ];
    let target = FixTarget::Position {
        path: PathBuf::from("app/Use.java"),
        line: 3,
        column: 5,
    };
    let mut offered = OfferedFixes::default();
    let (selected_sf, action, _) = select_view_action(
        &db,
        &vfs,
        &FormatConfigs::default(),
        &views,
        &target,
        "add-import:dep.Helper",
        &mut offered,
    )
    .expect("expected matching fix");
    assert_eq!(selected_sf.file_id(&db), view_high);
    assert_eq!(action.id.as_str(), "add-import:dep.Helper");
}
