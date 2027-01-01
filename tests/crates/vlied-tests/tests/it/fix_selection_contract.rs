// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_diagnostics::{Diagnostic, Severity};
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_sync_dispatch::FormatConfigs;
use vlie_vfs::Vfs;
use vlied_edit_commands::fix::*;

#[test]
fn offered_fix_deduplication_preserves_order_and_uses_one_lookup_per_candidate() {
    let _cache = crate::engine_test_cache();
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
        offered.ordered(),
        (0..128).map(|n| candidate(n, "first")).collect::<Vec<_>>()
    );
    assert_eq!(OFFERED_MEMBERSHIP.with(std::cell::Cell::get), 256);
}

#[test]
fn multi_view_selection_picks_most_severe_view_matching_merge_views() {
    let _cache = crate::engine_test_cache();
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
