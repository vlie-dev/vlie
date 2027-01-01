// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The guard's own examples: sources and manifests that must pass or fail,
//! including opt-outs spelled inside comments and literals, which are not
//! code. They sit in string literals, so the workspace scan passes over them.

use super::manifest::salsa_dependencies;
use super::scan::{Problem, audit, mask};

fn findings(src: &str) -> Vec<(usize, String, Problem)> {
    audit(src)
        .0
        .into_iter()
        .map(|f| (f.line, f.item, f.problem))
        .collect()
}

fn count(src: &str) -> usize {
    audit(src).1
}

#[test]
fn a_named_blocker_passes_past_doc_comments_and_attributes() {
    let src = r#"
// SAFETY: `unsafe(non_salsa_values)` suppresses the check because the
// output's `ExprId` is a `la_arena::Idx<T>`, a foreign type.
/// Docs.
#[inline]
#[salsa::tracked(returns(clone), unsafe(non_salsa_values))]
fn body<'db>(db: &'db dyn Db) -> Arc<Body<'db>> {}
"#;
    assert_eq!(count(src), 1);
    assert_eq!(findings(src), []);
}

#[test]
fn a_missing_comment_is_reported_with_its_function() {
    let src = "\n#[salsa::tracked(unsafe(non_salsa_values))]\npub(crate) fn body() {}\n";
    assert_eq!(findings(src), [(2, "body".to_owned(), Problem::Missing)]);
}

#[test]
fn an_empty_comment_is_reported() {
    let src = "// SAFETY:\n#[salsa::tracked(unsafe(non_salsa_values))]\nfn body() {}\n";
    assert_eq!(findings(src), [(2, "body".to_owned(), Problem::Empty)]);
}

#[test]
fn a_generic_comment_is_reported() {
    let src = "// SAFETY: Foreign arena indices are owned integers.\n\
               #[salsa::tracked(unsafe(non_salsa_values))]\nfn uses() {}\n";
    assert_eq!(findings(src), [(2, "uses".to_owned(), Problem::NoBlocker)]);
}

#[test]
fn a_comment_naming_only_the_trait_is_reported() {
    let src = "// SAFETY: suppresses the `SalsaValue` check for `unsafe(non_salsa_values)`.\n\
               #[salsa::tracked(unsafe(non_salsa_values))]\nfn uses() {}\n";
    assert_eq!(findings(src), [(2, "uses".to_owned(), Problem::NoBlocker)]);
}

#[test]
fn a_cross_reference_is_reported() {
    let src = "// SAFETY: as on `function_body`: the sites hold `la_arena::Idx` ids.\n\
               #[salsa::tracked(unsafe(non_salsa_values))]\nfn sites() {}\n";
    assert_eq!(
        findings(src),
        [(2, "sites".to_owned(), Problem::CrossReference)]
    );
}

#[test]
fn a_cross_reference_beside_a_named_type_is_reported() {
    let src = "// SAFETY: `unsafe(non_salsa_values)` as on `function_body`: the sites\n\
               // hold the body's `la_arena::Idx` ids, a foreign type.\n\
               #[salsa::tracked(unsafe(non_salsa_values))]\nfn sites() {}\n";
    assert_eq!(
        findings(src),
        [(3, "sites".to_owned(), Problem::CrossReference)]
    );
}

#[test]
fn a_phrase_inside_a_word_is_no_cross_reference() {
    let src = "// SAFETY: the alias `SmolStr` is foreign; unlike `Name`, it can't derive.\n\
               #[salsa::tracked(unsafe(non_salsa_values))]\nfn alias() {}\n";
    assert_eq!(findings(src), []);
}

#[test]
fn a_phrase_before_a_type_name_is_no_cross_reference() {
    for explanation in [
        "the key is a foreign type like `SmolStr`, which owns its bytes.",
        "the ids are plain u32s, as in `la_arena::Idx<T>`, a foreign type.",
        "`BindingId` is foreign; it holds an integer like `u32`, no borrow.",
    ] {
        let src = format!(
            "// SAFETY: {explanation}\n\
             #[salsa::tracked(unsafe(non_salsa_values))]\nfn ids() {{}}\n"
        );
        assert_eq!(count(&src), 1, "{explanation}");
        assert_eq!(findings(&src), [], "{explanation}");
    }
}

#[test]
fn a_phrase_before_a_qualified_item_name_is_a_cross_reference() {
    for name in ["vlie_hir_queries::function_body", "FileImportMap::explicit"] {
        let src = format!(
            "// SAFETY: `SmolStr` is foreign, as on `{name}`.\n\
             #[salsa::tracked(unsafe(non_salsa_values))]\nfn names() {{}}\n"
        );
        assert_eq!(
            findings(&src),
            [(2, "names".to_owned(), Problem::CrossReference)],
            "{name}"
        );
    }
}

#[test]
fn a_multiline_attribute_is_found_and_judged() {
    let src = r#"
// SAFETY: the output's `BindingId` is a `la_arena::Idx<T>`, a foreign type.
#[salsa::tracked(
cycle_initial = initial,
returns(clone),
unsafe(non_salsa_values)
)]
fn inference() {}

#[salsa::tracked(
returns(clone),
unsafe(non_salsa_values)
)]
fn undocumented() {}
"#;
    assert_eq!(count(src), 2);
    assert_eq!(
        findings(src),
        [(10, "undocumented".to_owned(), Problem::Missing)]
    );
}

#[test]
fn a_comment_above_another_multiline_attribute_still_counts() {
    let src = r#"
// SAFETY: the output's `ScopeIdx` is a `la_arena::Idx<T>`, a foreign type.
#[expect(
clippy::too_many_arguments,
reason = "fixture"
)]
#[salsa::tracked(unsafe(non_salsa_values))]
fn scoped() {}
"#;
    assert_eq!(findings(src), []);
}

#[test]
fn a_comment_cut_off_by_a_blank_line_or_code_is_unrelated() {
    let src = r#"
// SAFETY: the output's `ExprId` is a `la_arena::Idx<T>`, a foreign type.

#[salsa::tracked(unsafe(non_salsa_values))]
fn after_blank() {}

// SAFETY: this one documents `unsafe { other() }` below: `Other` is fine.
fn other() {}
#[salsa::tracked(unsafe(non_salsa_values))]
fn after_code() {}
"#;
    assert_eq!(
        findings(src),
        [
            (4, "after_blank".to_owned(), Problem::Missing),
            (9, "after_code".to_owned(), Problem::Missing),
        ]
    );
}

#[test]
fn the_nearest_safety_comment_is_judged() {
    let src = r#"
// SAFETY: names `SmolStr`, but belongs to the comment before.
// A plain comment.
//
// SAFETY: as for `other`.
#[salsa::tracked(unsafe(non_salsa_values))]
fn nearest() {}
"#;
    assert_eq!(
        findings(src),
        [(6, "nearest".to_owned(), Problem::CrossReference)]
    );
}

#[test]
fn a_doc_comment_does_not_extend_the_explanation() {
    let src = r#"
// SAFETY: no type named here.
/// Docs naming `SmolStr`.
#[salsa::tracked(unsafe(non_salsa_values))]
fn docs() {}
"#;
    assert_eq!(findings(src), [(4, "docs".to_owned(), Problem::NoBlocker)]);
}

#[test]
fn field_proofs_are_judged_with_their_field() {
    let src = r#"
#[derive(salsa::SalsaValue)]
struct Index<'db> {
// SAFETY: the key `SmolStr` is a foreign type; the proof checks the values.
#[salsa_value(unsafe(prove(TypeId<'db>: salsa::SalsaValue)))]
by_name: FxHashMap<SmolStr, TypeId<'db>>,
#[salsa_value(unsafe(prove_safe_to_retain_manually))]
pub(crate) names: FxHashSet<SmolStr>,
}
"#;
    assert_eq!(count(src), 2);
    assert_eq!(findings(src), [(7, "names".to_owned(), Problem::Missing)]);
}

#[test]
fn raw_identifiers_are_read_whole() {
    let src = r##"
struct Index<'db> {
// SAFETY: the key `SmolStr` is a foreign type; the proof checks the values.
#[salsa_value(unsafe(prove(TypeId<'db>: salsa::SalsaValue)))]
r#type: FxHashMap<SmolStr, TypeId<'db>>,
#[salsa_value(unsafe(prove_safe_to_retain_manually))]
#[doc(hidden)]
pub(crate) r#fn: FxHashSet<SmolStr>,
}
#[salsa::tracked(unsafe(non_salsa_values))]
fn r#match() {}
"##;
    assert_eq!(count(src), 3);
    assert_eq!(
        findings(src),
        [
            (6, "r#fn".to_owned(), Problem::Missing),
            (10, "r#match".to_owned(), Problem::Missing),
        ]
    );
}

#[test]
fn a_hash_that_opens_no_attribute_is_passed_over() {
    let src = "#[salsa::tracked(unsafe(non_salsa_values))]\n# ) fn after_hash() {}\n";
    assert_eq!(
        findings(src),
        [(1, "after_hash".to_owned(), Problem::Missing)]
    );
}

#[test]
fn opt_outs_in_comments_and_literals_are_not_code() {
    let src = r###"
// #[salsa::tracked(unsafe(non_salsa_values))]
/* #[salsa::tracked(unsafe(non_salsa_values))] /* nested */ */
const A: &str = "#[salsa::tracked(unsafe(non_salsa_values))]";
const B: &str = r#"#[salsa::tracked(unsafe(non_salsa_values))] "quoted" "#;
const C: &[u8] = b"#[salsa::tracked(unsafe(non_salsa_values))]\"";
const D: char = '"';
const E: char = '\'';
fn f<'db>(x: &'db str) -> char { 'x' }
/// `#[salsa::tracked(unsafe(non_salsa_values))]` in a doc comment.
fn g() {}
"###;
    assert_eq!(count(src), 0);
    assert_eq!(findings(src), []);
}

#[test]
fn code_after_a_lifetime_and_char_literals_is_still_scanned() {
    let src = r#"
fn quote<'db>(_: &'db str) -> char { '"' }
#[salsa::tracked(unsafe(non_salsa_values))]
fn after_literals() {}
"#;
    assert_eq!(
        findings(src),
        [(3, "after_literals".to_owned(), Problem::Missing)]
    );
}

#[test]
fn masking_keeps_offsets_and_line_breaks() {
    let src = "a // é\n\"ü\nx\" 'ß' b\n";
    let masked = mask(src);
    assert_eq!(masked.len(), src.len());
    assert_eq!(masked.matches('\n').count(), src.matches('\n').count());
    assert!(masked.starts_with("a "));
    assert!(masked.trim_end().ends_with('b'));
}

fn manifest(text: &str) -> toml::Table {
    toml::from_str(text).expect("fixture manifests parse")
}

#[test]
fn a_manifest_without_salsa_passes() {
    let crate_manifest = manifest(
        r#"
[package]
name = "fixture"
[dependencies]
smol_str = { workspace = true }
salsa-free = "1"
[target.'cfg(unix)'.dependencies]
libc = "0.2"
[dev-dependencies]
tempfile = "3"
"#,
    );
    let workspace = manifest("[workspace.dependencies]\nsmol_str = \"0.3\"\n");
    assert_eq!(
        salsa_dependencies(&crate_manifest, &workspace),
        Vec::<String>::new()
    );
}

#[test]
fn every_salsa_dependency_form_is_found() {
    let crate_manifest = manifest(
        r#"
[package]
name = "fixture"
[dependencies]
salsa = "0.28"
db = { package = "salsa", version = "0.28", optional = true }
inherited = { workspace = true }
salsa-free = "1"
[build-dependencies]
salsa-macros = "0.28"
[dev-dependencies]
salsa = { workspace = true }
[target.'cfg(unix)'.dependencies]
salsa = "0.28"
"#,
    );
    let workspace = manifest(
        "[workspace.dependencies]\ninherited = { package = \"salsa\", version = \"0.28\" }\n",
    );
    let mut found = salsa_dependencies(&crate_manifest, &workspace);
    found.sort();
    assert_eq!(
        found,
        [
            "build-dependencies.salsa-macros",
            "dependencies.db",
            "dependencies.inherited",
            "dependencies.salsa",
            "dev-dependencies.salsa",
            "target.cfg(unix).dependencies.salsa",
        ]
    );
}
