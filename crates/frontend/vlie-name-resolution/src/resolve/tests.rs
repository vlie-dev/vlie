// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use super::*;
use crate::import_map::file_import_map;
use vlie_name_completion::CompletionCandidateKind;
use vlie_declaration_types::ItemLoc;
use vlie_item_tree::Visibility;
use vlie_hir_queries::{FunctionLoc, ScopeKind, function_body};
use vlie_salsa::{DeclOrigin, TestDb};

/// Build a `FunctionLoc` for the `member_idx`-th member of the file's first
/// top-level class.
fn func_loc(db: &TestDb, sf: vlie_salsa::SourceFile, member_idx: u32) -> FunctionLoc<'_> {
    FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        ItemLoc::top_level(0),
        member_idx,
    )
}

// These tests resolve below inference, so resolution reads only written facts.

fn resolve_name_in_body<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    ns: Namespace,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    super::resolve_name_in_body(
        db,
        file_import_map,
        func,
        body,
        scope,
        name,
        ns,
        &WrittenFacts,
    )
}

fn resolve_name_in_body_any<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    ns: Namespace,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    super::resolve_name_in_body_any(
        db,
        file_import_map,
        func,
        body,
        scope,
        name,
        ns,
        &WrittenFacts,
    )
}

fn resolve_callee_in_body<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    super::resolve_callee_in_body(db, file_import_map, func, body, scope, name, &WrittenFacts)
}

fn resolve_path<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    path: &Path,
) -> PathResolution<'db> {
    super::resolve_path(db, file_import_map, func, body, scope, path, &WrittenFacts)
}

fn visible_names_at<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    scope: ScopeIdx<'db>,
    ns: Namespace,
    prefix: Option<&str>,
) -> Vec<vlie_name_completion::CompletionCandidate<'db>> {
    vlie_name_completion::visible_names_at(db, func, scope, ns, prefix, &WrittenFacts)
}

/// The innermost `Block` or `Declaration` scope in the body, where the last
/// local is in scope, falling back to the root scope.
fn innermost_block_scope<'db>(bws: &vlie_hir_queries::BodyWithSourceMap<'db>) -> ScopeIdx<'db> {
    bws.scopes
        .iter()
        .rfind(|(_, s)| matches!(s.kind, ScopeKind::Block | ScopeKind::Declaration))
        .map(|(idx, _)| idx)
        .unwrap_or(bws.scopes.root)
}

#[test]
fn step1_local_shadows_outer_binding() {
    let (mut db, sf) =
        TestDb::single_java("class A { int f; void m(int f) { int f = 2; int y = f; } }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 1); // member 0 = field f, member 1 = m
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);
    let scope = innermost_block_scope(&bws);

    let result = resolve_name_in_body(db.db(), &map, func, &bws, scope, "f", Namespace::Value);
    assert_eq!(result.len(), 1);
    assert!(matches!(result[0], ResolvedName::Local(_)));
    // It must be the inner `int f = 2`, not the parameter or the field —
    // verify by checking it's the binding with the innermost scope's last entry.
    let ResolvedName::Local(binding_id) = result[0] else {
        unreachable!()
    };
    assert_eq!(bws.body.bindings[binding_id].name, "f");
}

#[test]
fn step3_enclosing_class_member_resolves() {
    let (mut db, sf) = TestDb::single_java("class A { int field; void m() { int y = 1; } }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 1); // member 0 = field, member 1 = m
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);
    let scope = bws.scopes.root;

    let result = resolve_name_in_body(db.db(), &map, func, &bws, scope, "field", Namespace::Value);
    assert_eq!(result.len(), 1);
    assert!(matches!(result[0], ResolvedName::Member { .. }));
}

#[test]
fn step4_explicit_import_resolves_to_type() {
    let mut db = TestDb::new();
    db.add_java("package com.example; public class Foo {}");
    let (sf, _) = db.add_java("package other; import com.example.Foo; class Bar { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let result = resolve_name_in_body(
        db.db(),
        &map,
        func,
        &bws,
        bws.scopes.root,
        "Foo",
        Namespace::Type,
    );
    assert_eq!(result.len(), 1);
    assert!(matches!(result[0], ResolvedName::Type(_)));
}

#[test]
fn step5_same_package_type_resolves_without_import() {
    let mut db = TestDb::new();
    db.add_java("package com.example; public class Foo {}");
    let (sf, _) = db.add_java("package com.example; class Bar { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let result = resolve_name_in_body(
        db.db(),
        &map,
        func,
        &bws,
        bws.scopes.root,
        "Foo",
        Namespace::Type,
    );
    assert_eq!(result.len(), 1);
    assert!(matches!(result[0], ResolvedName::Type(_)));
}

#[test]
fn step5_default_package_type_resolves_without_import() {
    // Regression for #258: with no `package` declaration,
    // `file_import_map.package` is `None`. `resolve_name_via_import_map`'s
    // same-package step must still fall back to the empty default-package
    // string instead of skipping it entirely.
    let mut db = TestDb::new();
    db.add_java("public class Foo {}");
    let (sf, _) = db.add_java("class Bar { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let result = resolve_name_in_body(
        db.db(),
        &map,
        func,
        &bws,
        bws.scopes.root,
        "Foo",
        Namespace::Type,
    );
    assert_eq!(result.len(), 1);
    assert!(matches!(result[0], ResolvedName::Type(_)));
}

#[test]
fn step6_star_import_resolves_type() {
    let mut db = TestDb::new();
    db.add_java("package com.example; public class Foo {}");
    let (sf, _) = db.add_java("package other; import com.example.*; class Bar { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let result = resolve_name_in_body(
        db.db(),
        &map,
        func,
        &bws,
        bws.scopes.root,
        "Foo",
        Namespace::Type,
    );
    assert_eq!(result.len(), 1);
    assert!(matches!(result[0], ResolvedName::Type(_)));
}

#[test]
fn namespace_mismatch_falls_through_to_next_step() {
    // "Item" is both a static-import alias (Value namespace, resolved at the
    // explicit-import sub-step) and a same-package type (Type namespace,
    // resolved at the package sub-step). A `Namespace::Type` query must not
    // stop at the explicit-import sub-step just because *something* named
    // "Item" was found there — it must fall through to the package sub-step
    // since that something doesn't match the requested namespace.
    let mut db = TestDb::new();
    db.add_java("package com.example; public class Foo { public static int Item; }");
    let (sf, _) = db.add_java(
        "package other; import static com.example.Foo.Item; class Item {} class Bar { void m() {} }",
    );
    db.seal_workspace();
    // Top-level item 0 is `class Item {}`, item 1 is `class Bar { void m() {} }`
    // (its own member 0); `func_loc` always targets top-level item 0, so this
    // test builds the `FunctionLoc` directly instead.
    let func = vlie_hir_queries::FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(1),
        0,
    );
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let value_result = resolve_name_in_body(
        db.db(),
        &map,
        func,
        &bws,
        bws.scopes.root,
        "Item",
        Namespace::Value,
    );
    assert!(
        matches!(value_result.first(), Some(ResolvedName::Member { .. })),
        "expected the static-import alias, got {value_result:?}"
    );

    let type_result = resolve_name_in_body(
        db.db(),
        &map,
        func,
        &bws,
        bws.scopes.root,
        "Item",
        Namespace::Type,
    );
    assert!(
        matches!(type_result.first(), Some(ResolvedName::Type(_))),
        "expected the same-package type after falling through the Value-only \
         explicit-import hit, got {type_result:?}"
    );
}

#[test]
fn step7_implicit_import_namespace_does_not_panic_on_miss() {
    // `String` is not in the workspace index (no bytecode bridge yet), so
    // the implicit java.lang.* star import cannot resolve it — but the
    // walk through all 7 steps must complete without panicking.
    let mut db = TestDb::new();
    let (sf, _) = db.add_java("package other; class Bar { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let result = resolve_name_in_body(
        db.db(),
        &map,
        func,
        &bws,
        bws.scopes.root,
        "String",
        Namespace::Type,
    );
    assert!(result.is_empty());
}

#[test]
fn unresolved_name_returns_empty_not_error() {
    let (mut db, sf) = TestDb::single_java("class A { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let result = resolve_name_in_body(
        db.db(),
        &map,
        func,
        &bws,
        bws.scopes.root,
        "doesNotExist",
        Namespace::Both,
    );
    assert!(result.is_empty());
}

#[test]
fn package_private_member_invisible_across_packages() {
    let mut db = TestDb::new();
    db.add_java("package com.a; class Owner { void hidden() {} }");
    let (sf, _) = db.add_java("package com.b; import com.a.Owner; class User { void m() {} }");
    db.seal_workspace();

    let index = vlie_declaration_index::workspace_type_index(db.db());
    let owner_type = index.lookup("com.a", "Owner")[0];

    let from_file = sf.file_id(db.db());
    let DeclOrigin::Source(owner_file) = owner_type.origin(db.db()) else {
        panic!("expected source origin");
    };
    assert!(!is_visible(
        db.db(),
        Visibility::PackagePrivate,
        owner_file,
        "com.a",
        from_file,
        "com.b",
    ));
    assert!(is_visible(
        db.db(),
        Visibility::PackagePrivate,
        owner_file,
        "com.a",
        owner_file,
        "com.a",
    ));
    assert!(is_visible(
        db.db(),
        Visibility::Public,
        owner_file,
        "com.a",
        from_file,
        "com.b"
    ));
}

#[test]
fn step4_explicit_import_of_package_private_type_is_invisible() {
    // A package-private (no-modifier) top-level class is not accessible from
    // another package even if an explicit import path happens to resolve it
    // structurally — step 4 must now filter it out, not just steps 1-3.
    let mut db = TestDb::new();
    db.add_java("package com.a; class Owner {}");
    let (sf, _) = db.add_java("package com.b; import com.a.Owner; class User { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let result = resolve_name_in_body(
        db.db(),
        &map,
        func,
        &bws,
        bws.scopes.root,
        "Owner",
        Namespace::Type,
    );
    assert!(
        result.is_empty(),
        "package-private type imported across packages must not resolve, got {result:?}"
    );
}

#[test]
fn step7_two_static_star_imports_contribute_one_joined_overload_set() {
    // JLS §7.5.4: a static-import-on-demand imports *every* accessible static
    // member with the given simple name from the named type, and §15.12.1 puts
    // every such method in scope into one candidate set. Two on-demand imports
    // that each declare an overload of the same name therefore contribute both
    // — lombok's `HandleGetter` statically star-imports `HandlerUtil.*` (a
    // 4-argument `toGetterName`) and `JavacHandlerUtil.*` (a 2-argument one)
    // and calls the 2-argument form. Stopping at the first star import that has
    // the name hid the real overload and reported J11001 for the arity of the
    // one that happened to be listed first.
    let mut db = TestDb::new();
    db.add_java("package a; public class Base { public static String pick(Object a, Object b, Object c, Object d) { return null; } }");
    db.add_java(
        "package a; public class Util { public static String pick(Object a, Object b) { return null; } }",
    );
    let (sf, _) = db.add_java(
        "package b; import static a.Base.*; import static a.Util.*; \
         class Caller { String m() { return null; } }",
    );
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let result = resolve_callee_in_body(db.db(), &map, func, &bws, bws.scopes.root, "pick");
    assert_eq!(
        result.len(),
        2,
        "both static-star-imported overloads must be candidates, got {result:?}"
    );
}

#[test]
fn resolve_name_in_body_any_recovers_what_resolve_name_in_body_filters() {
    // resolve_name_in_body_any exists precisely so a caller can tell "not
    // found anywhere" (also empty here) apart from "found, but inaccessible"
    // (non-empty here) — resolve_name_in_body alone conflates the two, since
    // an invisible candidate falls through to later steps exactly like a
    // true miss. Same fixture as the test above, with the unfiltered variant.
    let mut db = TestDb::new();
    db.add_java("package com.a; class Owner {}");
    let (sf, _) = db.add_java("package com.b; import com.a.Owner; class User { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let filtered = resolve_name_in_body(
        db.db(),
        &map,
        func,
        &bws,
        bws.scopes.root,
        "Owner",
        Namespace::Type,
    );
    assert!(filtered.is_empty(), "sanity: still filtered");

    let unfiltered = resolve_name_in_body_any(
        db.db(),
        &map,
        func,
        &bws,
        bws.scopes.root,
        "Owner",
        Namespace::Type,
    );
    assert_eq!(unfiltered.len(), 1);
    assert!(matches!(unfiltered[0], ResolvedName::Type(_)));
}

#[test]
fn step5_package_private_type_in_same_package_is_visible() {
    // Control case: the same package-private type must still resolve when
    // referenced from within its own package (no regression from the fix above).
    let mut db = TestDb::new();
    db.add_java("package com.a; class Owner {}");
    let (sf, _) = db.add_java("package com.a; class User { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let result = resolve_name_in_body(
        db.db(),
        &map,
        func,
        &bws,
        bws.scopes.root,
        "Owner",
        Namespace::Type,
    );
    assert_eq!(result.len(), 1);
    assert!(matches!(result[0], ResolvedName::Type(_)));
}

#[test]
fn step6_star_import_of_package_private_type_is_invisible() {
    // Same as the explicit-import case, but through a star import — steps 6/7
    // share the same `TypeIndex::lookup` path and must filter identically.
    let mut db = TestDb::new();
    db.add_java("package com.a; class Owner {}");
    let (sf, _) = db.add_java("package com.b; import com.a.*; class User { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let result = resolve_name_in_body(
        db.db(),
        &map,
        func,
        &bws,
        bws.scopes.root,
        "Owner",
        Namespace::Type,
    );
    assert!(
        result.is_empty(),
        "package-private type via star import across packages must not resolve, got {result:?}"
    );
}

#[test]
fn step2_extension_receiver_private_member_across_files_is_invisible() {
    // Kotlin `private` on a class member is file-scoped (Visibility::Private
    // => decl_file == from_file). An extension function declared in a
    // different file must not see the receiver's private member through the
    // step-2 implicit-receiver walk.
    let mut db = TestDb::new();
    db.add_kotlin("package com.example\nclass Foo { private val secret: Int = 0 }");
    let (sf, _) = db.add_kotlin("package com.example\nfun Foo.use() { val x = secret }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);
    let scope = innermost_block_scope(&bws);

    let result = resolve_name_in_body(db.db(), &map, func, &bws, scope, "secret", Namespace::Value);
    assert!(
        result.is_empty(),
        "private member of another file's class must not resolve via extension receiver, got {result:?}"
    );
}

#[test]
fn extension_receiver_does_not_expose_enum_entries() {
    let mut db = TestDb::new();
    db.add_kotlin("package com.example\nenum class Lang { AUTO, UNKNOWN }");
    let (sf, _) = db.add_kotlin("package com.example\nfun Lang.use() { val x = AUTO }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);
    let scope = innermost_block_scope(&bws);

    let result = resolve_name_in_body(db.db(), &map, func, &bws, scope, "AUTO", Namespace::Value);
    assert!(
        result.is_empty(),
        "enum entry must not resolve through an extension receiver, got {result:?}"
    );

    let visible = visible_names_at(db.db(), func, scope, Namespace::Value, None);
    assert!(
        !visible.iter().any(|c| c.name == "AUTO"),
        "enum entry must not appear as an extension-receiver completion candidate, got {visible:?}"
    );
}

#[test]
fn cross_language_java_imports_kotlin_type() {
    let mut db = TestDb::new();
    db.add_kotlin("package com.example\nclass KType");
    let (sf, _) = db.add_java("package other; import com.example.KType; class Bar { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let result = resolve_name_in_body(
        db.db(),
        &map,
        func,
        &bws,
        bws.scopes.root,
        "KType",
        Namespace::Type,
    );
    assert_eq!(result.len(), 1);
    assert!(matches!(result[0], ResolvedName::Type(_)));
}

#[test]
fn resolve_path_package_then_type() {
    let mut db = TestDb::new();
    db.add_java("package com.example; public class Foo {}");
    let (sf, _) = db.add_java("package other; class Bar { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    // Package-qualified path resolves through package segments to the type,
    // while a nonexistent package path stays Unresolved.
    let path = Path {
        segments: Box::new([
            SmolStr::new("com"),
            SmolStr::new("example"),
            SmolStr::new("Foo"),
        ]),
    };
    let result = resolve_path(db.db(), &map, func, &bws, bws.scopes.root, &path);
    assert!(
        matches!(result, PathResolution::Resolved(ref names) if matches!(names.as_slice(), [ResolvedName::Type(_)])),
        "expected com.example.Foo to resolve to Type, got {result:?}"
    );

    let missing = Path {
        segments: Box::new([
            SmolStr::new("no"),
            SmolStr::new("such"),
            SmolStr::new("Type"),
        ]),
    };
    assert_eq!(
        resolve_path(db.db(), &map, func, &bws, bws.scopes.root, &missing),
        PathResolution::Unresolved
    );
}

/// REQ-9716: the head of a Kotlin path is read, not called, so a member
/// function of its name ends no lookup before the property further out.
#[test]
fn resolve_path_head_passes_over_a_function_of_its_name() {
    let mut db = TestDb::new();
    let (sf, _) = db.add_kotlin("val names: Int = 1\nclass T { fun names() {}\n fun f() {} }");
    db.seal_workspace();
    let file = sf.file_id(db.db());
    let func = FunctionLoc::of_member(db.db(), file, ItemLoc::top_level(1), 1);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);
    let path = Path {
        segments: Box::new([SmolStr::new("names"), SmolStr::new("size")]),
    };
    let result = resolve_path(db.db(), &map, func, &bws, bws.scopes.root, &path);
    let PathResolution::NeedsInference {
        resolved_prefix, ..
    } = result
    else {
        panic!("the property needs inference: {result:?}");
    };
    let ResolvedName::Member {
        owner,
        member_index: 0,
    } = resolved_prefix
    else {
        panic!("the top-level property, the file's first item: {resolved_prefix:?}");
    };
    assert!(owner.fqn(db.db()).class_path[0].as_str().ends_with("Kt"));
}

#[test]
fn resolve_path_type_dot_static_member() {
    let mut db = TestDb::new();
    db.add_java("package com.example; public class Foo { public static int bar; }");
    let (sf, _) = db.add_java("package other; import com.example.Foo; class Bar { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let path = Path {
        segments: Box::new([SmolStr::new("Foo"), SmolStr::new("bar")]),
    };
    let result = resolve_path(db.db(), &map, func, &bws, bws.scopes.root, &path);
    match result {
        PathResolution::Resolved(candidates) => {
            assert_eq!(candidates.len(), 1);
            assert!(matches!(candidates[0], ResolvedName::Member { .. }));
        }
        other => panic!("expected Resolved, got {other:?}"),
    }
}

/// The members and types a qualified name in a Kotlin function names, as
/// `Owner.member` or a class name.
fn kotlin_path(source: &str, segments: &[&str]) -> Vec<String> {
    let mut db = TestDb::new();
    let (sf, _) = db.add_kotlin(source);
    db.seal_workspace();
    let func = vlie_hir_queries::file_functions(db.db(), sf)[0];
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);
    let path = Path {
        segments: segments.iter().map(SmolStr::new).collect(),
    };
    let class = |id: vlie_salsa::TypeId<'_>| id.fqn(db.db()).class_path.join(".");
    match resolve_path(db.db(), &map, func, &bws, bws.scopes.root, &path) {
        PathResolution::Resolved(names) => names
            .iter()
            .map(|name| match name {
                ResolvedName::Type(id) => class(*id),
                ResolvedName::Member {
                    owner,
                    member_index,
                } => {
                    let decl = vlie_declaration_index::type_decl(db.db(), *owner);
                    let member = decl.member(db.db(), *member_index).unwrap();
                    format!("{}.{}", class(*owner), member.name.as_str())
                }
                other => format!("{other:?}"),
            })
            .collect(),
        other => vec![format!("{other:?}")],
    }
}

#[test]
fn resolve_path_reaches_nested_types_and_companions() {
    let source = "fun use() {}\n\
        class A { val inst = 1; class N { object D { val v = 1 } }\n\
            companion object { val c = 1; fun f() = 1; fun f(x: Int) = 2 } }\n\
        enum class E { ONE }\n\
        fun A(x: Int) = 1\n";
    assert_eq!(kotlin_path(source, &["A", "N"]), ["A.N"]);
    assert_eq!(kotlin_path(source, &["A", "N", "D", "v"]), ["A.N.D.v"]);
    assert_eq!(kotlin_path(source, &["A", "c"]), ["A.Companion.c"]);
    assert_eq!(
        kotlin_path(source, &["A", "Companion", "c"]),
        ["A.Companion.c"]
    );
    assert_eq!(
        kotlin_path(source, &["A", "f"]),
        ["A.Companion.f", "A.Companion.f"]
    );
    assert_eq!(kotlin_path(source, &["E", "ONE"]), ["E.ONE"]);
    // An instance member takes an instance, not the class's name.
    assert_eq!(kotlin_path(source, &["A", "inst"]), ["Unresolved"]);
}

#[test]
fn resolve_path_value_dot_field_needs_inference() {
    let (mut db, sf) =
        TestDb::single_java("class A { void m() { Object local = null; int y = 1; } }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);
    let scope = innermost_block_scope(&bws);

    let path = Path {
        segments: Box::new([SmolStr::new("local"), SmolStr::new("someField")]),
    };
    let result = resolve_path(db.db(), &map, func, &bws, scope, &path);
    match result {
        PathResolution::NeedsInference {
            resolved_prefix,
            remaining,
        } => {
            assert!(matches!(resolved_prefix, ResolvedName::Local(_)));
            assert_eq!(remaining.as_ref(), [SmolStr::new("someField")]);
        }
        other => panic!("expected NeedsInference, got {other:?}"),
    }
}

#[test]
fn resolve_path_empty_segments_is_unresolved() {
    let (mut db, sf) = TestDb::single_java("class A { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let path = Path {
        segments: Box::new([]),
    };
    let result = resolve_path(db.db(), &map, func, &bws, bws.scopes.root, &path);
    assert_eq!(result, PathResolution::Unresolved);
}

// ── visible_names_at tests ───────────────────────────────────────────

/// The names visible at the last local of the first method of `source`.
fn visible_at_last_local(source: &str) -> Vec<String> {
    let (mut db, sf) = TestDb::single_java(source);
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let scope = innermost_block_scope(&bws);
    visible_names_at(db.db(), func, scope, Namespace::Value, None)
        .iter()
        .map(|c| c.name.to_string())
        .collect()
}

#[test]
fn visible_names_follow_pattern_introduction() {
    // JLS 6.3.2.2: `s` is in scope after the `if` only when its then branch
    // can't complete normally.
    let abrupt = visible_at_last_local(
        "class A { void m(Object o) { if (!(o instanceof String s)) return; int k = 0; } }",
    );
    assert!(abrupt.iter().any(|n| n == "s"), "got {abrupt:?}");
    let normal = visible_at_last_local(
        "class A { void m(Object o) { if (!(o instanceof String s)) { o = null; } int k = 0; } }",
    );
    assert!(!normal.iter().any(|n| n == "s"), "got {normal:?}");
}

#[test]
fn visible_names_includes_locals_and_params() {
    let (mut db, sf) = TestDb::single_java("class A { void m(int x) { int y = 1; int z = 2; } }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let scope = innermost_block_scope(&bws);

    let result = visible_names_at(db.db(), func, scope, Namespace::Value, None);
    let names: Vec<_> = result.iter().map(|c| c.name.as_str()).collect();
    // Should include param x, locals y and z.
    assert!(
        names.contains(&"x"),
        "expected param x in visible names, got {names:?}"
    );
    assert!(
        names.contains(&"y"),
        "expected local y in visible names, got {names:?}"
    );
    assert!(
        names.contains(&"z"),
        "expected local z in visible names, got {names:?}"
    );
}

#[test]
fn visible_names_prefix_filter() {
    let (mut db, sf) = TestDb::single_java("class A { void m(int x, int y) { int xy = 1; } }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let scope = innermost_block_scope(&bws);

    let result = visible_names_at(db.db(), func, scope, Namespace::Value, Some("x"));
    let names: Vec<_> = result.iter().map(|c| c.name.as_str()).collect();
    assert!(
        names.contains(&"x"),
        "prefix 'x' should match x, got {names:?}"
    );
    assert!(
        names.contains(&"xy"),
        "prefix 'x' should match xy, got {names:?}"
    );
}

#[test]
fn visible_names_includes_enclosing_class_members() {
    let (mut db, sf) =
        TestDb::single_java("class A { int alpha; int beta; void m() { int y = 1; } }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 2); // member 2 = void m()
    let bws = function_body(db.db(), func);
    let scope = innermost_block_scope(&bws);

    let result = visible_names_at(db.db(), func, scope, Namespace::Value, None);
    let names: Vec<_> = result.iter().map(|c| c.name.as_str()).collect();
    assert!(
        names.contains(&"alpha"),
        "expected field alpha, got {names:?}"
    );
    assert!(
        names.contains(&"beta"),
        "expected field beta, got {names:?}"
    );
    assert!(names.contains(&"y"), "expected local y, got {names:?}");
}

#[test]
fn visible_names_local_shadows_enclosing_member() {
    let (mut db, sf) = TestDb::single_java("class A { int alpha; void m() { int alpha = 2; } }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 1);
    let bws = function_body(db.db(), func);
    let scope = innermost_block_scope(&bws);

    let result = visible_names_at(db.db(), func, scope, Namespace::Value, None);
    // "alpha" should appear only once and its kind should be Local (Layer 1 wins over Layer 2/3).
    let alphas: Vec<_> = result.iter().filter(|c| c.name == "alpha").collect();
    assert_eq!(
        alphas.len(),
        1,
        "alpha should appear exactly once (deduplicated), got {alphas:?}"
    );
    assert!(
        matches!(alphas[0].kind, CompletionCandidateKind::Local(_)),
        "alpha should be local, not member"
    );
}

#[test]
fn visible_names_include_what_an_extension_receiver_inherits() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun Dog.f() { val y = 1 }\n\
         interface Named { val title: String }\n\
         open class Animal { val legs = 4\n private val hidden = 1\n fun eat() {} }\n\
         class Dog : Animal(), Named { override val title = \"\"\n val tail = 1\n \
         private val secret = 1 }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
    let bws = function_body(db.db(), func);
    let scope = innermost_block_scope(&bws);
    let result = visible_names_at(db.db(), func, scope, Namespace::Value, None);
    let named = |name: &str| result.iter().filter(|c| c.name == name).count();
    for name in ["tail", "legs", "eat", "title"] {
        assert_eq!(named(name), 1, "{name} in {result:?}");
    }
    for name in ["hidden", "secret"] {
        assert_eq!(named(name), 0, "{name} in {result:?}");
    }
}

#[test]
fn visible_names_includes_explicit_import_types() {
    let mut db = TestDb::new();
    db.add_java("package com.example; public class Foo {}");
    let (sf, _) = db.add_java("package other; import com.example.Foo; class Bar { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);

    let result = visible_names_at(db.db(), func, bws.scopes.root, Namespace::Type, None);
    let names: Vec<_> = result.iter().map(|c| c.name.as_str()).collect();
    assert!(
        names.contains(&"Foo"),
        "expected Foo from explicit import, got {names:?}"
    );
}

#[test]
fn visible_names_includes_same_package_types() {
    let mut db = TestDb::new();
    db.add_java("package com.example; public class Foo {}");
    let (sf, _) = db.add_java("package com.example; class Bar { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);

    let result = visible_names_at(db.db(), func, bws.scopes.root, Namespace::Type, None);
    let names: Vec<_> = result.iter().map(|c| c.name.as_str()).collect();
    assert!(
        names.contains(&"Foo"),
        "expected Foo from same package, got {names:?}"
    );
    assert!(
        names.contains(&"Bar"),
        "expected Bar from same package, got {names:?}"
    );
}

#[test]
fn visible_names_includes_default_package_types() {
    // Regression for #258: no `package` declaration means
    // `file_import_map.package` is `None`. Completion's same-package
    // layer must still fall back to the empty default-package string
    // instead of skipping same-file siblings entirely.
    let mut db = TestDb::new();
    db.add_java("public class Foo {}");
    let (sf, _) = db.add_java("class Bar { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);

    let result = visible_names_at(db.db(), func, bws.scopes.root, Namespace::Type, None);
    let names: Vec<_> = result.iter().map(|c| c.name.as_str()).collect();
    assert!(
        names.contains(&"Foo"),
        "expected Foo from the default package, got {names:?}"
    );
    assert!(
        names.contains(&"Bar"),
        "expected Bar from the default package, got {names:?}"
    );
}

#[test]
fn visible_names_star_import_types_included() {
    let mut db = TestDb::new();
    db.add_java("package com.example; public class Foo {}");
    let (sf, _) = db.add_java("package other; import com.example.*; class Bar { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);

    let result = visible_names_at(db.db(), func, bws.scopes.root, Namespace::Type, None);
    let names: Vec<_> = result.iter().map(|c| c.name.as_str()).collect();
    assert!(
        names.contains(&"Foo"),
        "expected Foo from star import, got {names:?}"
    );
}

#[test]
fn visible_names_empty_for_empty_scope() {
    let (mut db, sf) = TestDb::single_java("class A { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);

    let result = visible_names_at(
        db.db(),
        func,
        bws.scopes.root,
        Namespace::Value,
        Some("nonexistent"),
    );
    assert!(
        result.is_empty(),
        "expected no candidates for prefix 'nonexistent'"
    );
}

#[test]
fn visible_names_kotlin_receiver_members_included() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Foo { val field1: Int = 0; val field2: Int = 0; fun test() {} }",
    );
    db.seal_workspace();
    let func = func_loc(&db, sf, 2); // member 0 = field1, 1 = field2, 2 = test
    let bws = function_body(db.db(), func);

    let result = visible_names_at(db.db(), func, bws.scopes.root, Namespace::Value, None);
    let names: Vec<_> = result.iter().map(|c| c.name.as_str()).collect();
    assert!(
        names.contains(&"field1"),
        "expected field1 from dispatch receiver, got {names:?}"
    );
    assert!(
        names.contains(&"field2"),
        "expected field2 from dispatch receiver, got {names:?}"
    );
}

#[test]
fn visible_names_kotlin_type_ns_excludes_implicit_receivers() {
    // For Type namespace, implicit receiver members should not be included.
    let (mut db, sf) = TestDb::single_kotlin("class Foo { val field1: Int = 0; fun test() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 1);
    let bws = function_body(db.db(), func);

    let result = visible_names_at(db.db(), func, bws.scopes.root, Namespace::Type, None);
    let field1 = result.iter().find(|c| c.name == "field1");
    assert!(
        field1.is_none(),
        "field1 should not appear in Type namespace"
    );
}

#[test]
fn enclosing_class_members_includes_differently_shaped_inherited_overload() {
    // Regression for #327: `Base` declares `foo(int)`; `Derived` declares a
    // *different-arity* overload `foo(int, int)` while still inheriting
    // `foo(int)`. JLS 8.4.8.1 only treats a subtype declaration as shadowing
    // an inherited member when it has the *same* signature — a same-named,
    // differently-shaped declaration must not hide the inherited overload.
    // `members_over_type_closure_impl` used to return as soon as `Derived`'s
    // own members were non-empty, never reaching `Base.foo(int)` at all, so
    // callers only ever saw the 2-arg overload — a real (arity-mismatch)
    // false positive on any 1-arg call.
    let (mut db, sf) = TestDb::single_java(
        "class Base { void foo(int x) {} } \
         class Derived extends Base { \
             void foo(int x, int y) {} \
             void m() { int y = 1; } \
         }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(1), 1);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let result = resolve_callee_in_body(db.db(), &map, func, &bws, bws.scopes.root, "foo");
    assert_eq!(
        result.len(),
        2,
        "expected both Derived's own foo(int,int) and the inherited Base.foo(int), got {result:?}"
    );
    assert!(
        result
            .iter()
            .all(|r| matches!(r, ResolvedName::Member { .. }))
    );
}

#[test]
fn enclosing_class_members_inherited_field_is_not_shadowed_by_own_same_named_method() {
    // JLS §6.5.6.1: fields and methods occupy separate namespaces — a bare
    // name used as a value expression always resolves to a field, never a
    // method of the same name. `Derived` declares its own method
    // `invocationListeners(...)` while inheriting a *field* of the same
    // name from `Base`; a for-each over the bare field name must still find
    // it. `members_over_type_closure_impl` used to track one shared
    // "already claimed" set across both namespaces, so `Derived`'s own
    // method (an "undetermined shape" `None` for shadowing purposes, same
    // as the field) marked the name as already seen and the inherited
    // field was dropped from the candidate set entirely (Mockito's
    // `MockSettingsImpl.invocationListenersContainsType`, J06005 "cannot
    // find method 'iterator'").
    let (mut db, sf) = TestDb::single_java(
        "class Base { protected java.util.List<String> invocationListeners; } \
         class Derived extends Base { \
             void invocationListeners(String... xs) {} \
             void m() {} \
         }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(1), 1);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let result = resolve_name_in_body(
        db.db(),
        &map,
        func,
        &bws,
        bws.scopes.root,
        "invocationListeners",
        Namespace::Value,
    );
    let base_tid = TypeId::new(
        db.db(),
        DeclOrigin::Source(sf.file_id(db.db())),
        vlie_declaration_index::compute_fqn(
            sf.file_id(db.db()),
            vlie_item_tree::queries::item_tree(db.db(), sf),
            &ItemLoc::top_level(0),
        ),
    );
    assert!(
        result
            .iter()
            .any(|r| matches!(r, ResolvedName::Member { owner, .. } if *owner == base_tid)),
        "expected the inherited Base field among the candidates (own method must not shadow \
         it across namespaces), got {result:?}"
    );
}

#[test]
fn enclosing_class_members_shadows_same_shape_override_declared_after_a_nested_class() {
    // Regression for #327: `member_arity` re-derived a member's ordinal by
    // skipping `Nested`/`TypeAlias` entries, but `SourceTypeDecl::build_members`
    // (which actually assigns each `MemberDecl`'s `member_index`) numbers by
    // raw position in `cls.members` — a `Nested`/`TypeAlias` sibling still
    // occupies a slot there even though it emits no `MemberDecl`. A class
    // declaring a nested type *before* an overriding method drifted
    // `member_arity`'s index by one past that nested type, so it silently
    // read some later member's arity as the override's own shape (often
    // wrong or absent), the override no longer matched the inherited
    // member's real shape, and both stayed in the candidate set as a
    // same-name, apparently-different-shape "overload" — a spurious
    // ambiguity between an override and the exact member it overrides.
    let (mut db, sf) = TestDb::single_java(
        "class Base { void foo(int x) {} } \
         class Derived extends Base { \
             static class Nested {} \
             void foo(int x) {} \
             void m() { int y = 1; } \
         }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(1), 2);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let result = resolve_callee_in_body(db.db(), &map, func, &bws, bws.scopes.root, "foo");
    assert_eq!(
        result.len(),
        1,
        "Derived's own foo(int) must shadow the inherited Base.foo(int) of the same shape, got {result:?}"
    );
}

#[test]
fn enclosing_class_members_keeps_differently_typed_same_arity_siblings_visible() {
    // Regression for #327: a member's "shape" for shadowing purposes used to
    // be just `(arity, is_vararg)` — two overloads with the same arity but
    // *different* parameter types (`assertThat(Iterable<T>)` vs.
    // `assertThat(Boolean)`, both arity 1) were treated as "the same
    // member". A subclass overriding only *one* of a multi-overload
    // inherited method (the AssertJ-shaped `assertThat` pattern: 8
    // arity-1 overloads in a base test class, one re-declared per concrete
    // test subclass to narrow its return type) then shadowed *every*
    // same-arity sibling, not just the one it actually overrides — the
    // other 7 silently vanished from the candidate set, so a call like
    // `assertThat(true)` never found `assertThat(Boolean)` at all.
    let (mut db, sf) = TestDb::single_java(
        "class Iterable {} class Boolean {} \
         class Base { \
             void foo(Iterable x) {} \
             void foo(Boolean x) {} \
         } \
         class Derived extends Base { \
             void foo(Iterable x) {} \
             void m() { int y = 1; } \
         }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(3), 1);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let result = resolve_callee_in_body(db.db(), &map, func, &bws, bws.scopes.root, "foo");
    assert_eq!(
        result.len(),
        2,
        "Derived's own foo(Iterable) must shadow only Base's same-typed sibling, leaving foo(Boolean) visible, got {result:?}"
    );
}

#[test]
fn enclosing_class_members_keeps_a_differently_shaped_overload_from_a_deeper_supertype_level() {
    // Regression for #327: vavr's `List` extends both `Seq` (declaring
    // `iterator(int index)`) and, one level further through `Traversable`,
    // the unrelated no-arg `iterator()`. The breadth-first supertype walk
    // stopped entirely as soon as *any* level yielded a new candidate — so
    // finding `Seq.iterator(int)` at the shallow level stopped the walk
    // before it ever reached `Traversable.iterator()` one level deeper,
    // even though the two have completely different shapes and neither
    // shadows the other. A bare `iterator()` call inside `List` itself then
    // had only the 1-arg candidate to resolve against, reporting a spurious
    // "expects 1 argument but 0 were provided" (J11001).
    let (mut db, sf) = TestDb::single_java(
        "interface Traversable { void iterator(); } \
         interface Seq extends Traversable { void iterator(int index); } \
         interface ListI extends Seq { \
             default void m() { iterator(); } \
         }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(2), 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let result = resolve_callee_in_body(db.db(), &map, func, &bws, bws.scopes.root, "iterator");
    assert_eq!(
        result.len(),
        2,
        "both Traversable's iterator() and Seq's iterator(int) must stay visible, got {result:?}"
    );
}

#[test]
fn enclosing_class_members_keeps_a_differently_shaped_overload_declared_on_a_nested_supertype() {
    // Byte Buddy's `AbstractInliningDynamicTypeBuilder.toTypeWriter()` (0-arg)
    // makes a bare call to the sibling overload `toTypeWriter(TypePool)`
    // declared two supertype hops up, on `DynamicType.Builder.AbstractBase
    // .UsingTypeWriter` — a class nested several levels deep. `member_arity`
    // computed a member's real `(arity, params)` shape by re-matching `owner`
    // against only *top-level* classes in the item tree, so it always
    // returned `None` for any member declared on a nested class; the
    // shadowing fallback for an undeterminable shape (`None => any_seen`)
    // then treated the nested class's `toTypeWriter(TypePool)` as shadowed by
    // the unrelated 0-arg `toTypeWriter()` found shallower, dropping it from
    // the candidate set entirely and reporting a spurious "expects 0
    // arguments but 1 was provided" (J11001).
    let (mut db, sf) = TestDb::single_java(
        "class Outer { \
             static class Base { \
                 void toTypeWriter() {} \
                 void toTypeWriter(Object typePool) {} \
             } \
             static class Adapter extends Base {} \
         } \
         class Client extends Outer.Adapter { \
             void toTypeWriter() { toTypeWriter(new Object()); } \
         }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(1), 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let result = resolve_callee_in_body(db.db(), &map, func, &bws, bws.scopes.root, "toTypeWriter");
    assert_eq!(
        result.len(),
        2,
        "both Client's own toTypeWriter() and Base's nested toTypeWriter(Object) \
         must stay visible, got {result:?}"
    );
}

#[test]
fn own_override_shadows_an_inherited_method_declared_with_a_type_variable_parameter() {
    // JLS §8.4.2: an override's signature is compared against the *erasure*
    // of the inherited one. jackson's `ToStringSerializerBase extends
    // StdSerializer<Object>` declares `serialize(Object, …)`, overriding the
    // inherited `serialize(T, …)`; the shadowing key used the written type
    // name, so `Object` and `T` looked like two different shapes and every
    // bare `serialize(...)` call saw both candidates and reported J11006.
    let (mut db, sf) = TestDb::single_java(
        "class G {} \
         abstract class Std<T> { public abstract void ser(T value, G g); } \
         abstract class Base extends Std<Object> { \
             public void ser(Object value, G g) {} \
             public void use(Object v, G g) { ser(v, g); } \
         }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(2), 1);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let result = resolve_callee_in_body(db.db(), &map, func, &bws, bws.scopes.root, "ser");
    assert_eq!(
        result.len(),
        1,
        "Base's own ser(Object, G) must shadow the inherited ser(T, G), got {result:?}"
    );
}

#[test]
fn own_override_shadows_an_inherited_method_via_concrete_supertype_type_argument() {
    // JLS §8.4.2: an override's signature is compared against the erasure of
    // the inherited one *after* substituting the type arguments the subtype
    // actually supplies for the supertype's type parameter — not the
    // supertype's own declared bound. jackson's `EnumMapDeserializer extends
    // ContainerDeserializerBase<EnumMap<?,?>>` (so `ValueDeserializer<T>`'s
    // `T` is concretely `EnumMap<?,?>`) overrides the inherited
    // `deserialize(JsonParser, DeserializationContext, T)` with
    // `deserialize(JsonParser, DeserializationContext, EnumMap result)`. `T`
    // is unbounded, so keying it by its declared bound gave `Object`, which
    // never matched the override's own `EnumMap` key, and every bare
    // `deserialize(p, ctxt, m)` call inside the class saw both as distinct
    // candidates and reported J11006.
    let (mut db, sf) = TestDb::single_java(
        "class P {} class C {} \
         class EnumMap {} \
         abstract class Base<T> { public abstract T ser(P p, C c, T value); } \
         abstract class Mid extends Base<EnumMap> {} \
         abstract class Impl extends Mid { \
             public EnumMap ser(P p, C c, EnumMap value) { return value; } \
             public EnumMap use(P p, C c, EnumMap value) { return ser(p, c, value); } \
         }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(5), 1);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let result = resolve_callee_in_body(db.db(), &map, func, &bws, bws.scopes.root, "ser");
    assert_eq!(
        result.len(),
        1,
        "Impl's own ser(P, C, EnumMap) must shadow the inherited ser(P, C, T), got {result:?}"
    );
}

#[test]
fn static_import_on_demand_resolves_an_inherited_member() {
    // JLS §6.5.5.1/§7.5.4: `import static Util.*` imports every accessible
    // static member of `Util`, inherited ones included. Looking only at
    // `Util`'s own declarations left an inherited helper unresolved at every
    // use site — jackson's `DatabindTestUtil.*` star import, where `q` and
    // `a2q` live on the `JacksonTestUtilBase` superclass.
    let mut db = TestDb::new();
    db.add_java("package p; public class Base { public static String q(String s) { return s; } }");
    db.add_java("package p; public class Util extends Base {}");
    let (sf, _) = db.add_java("import static p.Util.*; class T { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let result = resolve_callee_in_body(db.db(), &map, func, &bws, bws.scopes.root, "q");
    assert!(
        result
            .iter()
            .any(|r| matches!(r, ResolvedName::Member { .. })),
        "`q`, inherited by `Util` from `Base`, must resolve through `import static p.Util.*`; \
         got {result:?}"
    );
}

#[test]
fn java_local_is_not_in_scope_before_its_own_declaration() {
    // JLS §6.3: the scope of a local variable declared in a block is the rest
    // of that block, beginning with its own initializer. A use *earlier* in
    // the block therefore refers to the field of the same name, not to the
    // local that shadows it further down.
    //
    // Every local of a block was registered in one block scope regardless of
    // where it was declared, so the earlier use bound to the local instead —
    // and definite-assignment then read it as a local read before assignment
    // (J21001) on code javac accepts. byte-buddy's test tree writes this
    // constantly: a `@Mock` field read at the top of a test method, then a
    // local of the same name declared part-way down (`TypePoolCacheProviderTest`,
    // `PluginEngineSourceFilteringTest`).
    let (mut db, sf) = TestDb::single_java(
        "class A { Object r; void m() { use(r); Object r = null; use(r); } \
                   static void use(Object o) {} }",
    );
    db.seal_workspace();
    let func = func_loc(&db, sf, 1); // member 0 = field r, member 1 = m
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    // Statements in source order; the first precedes the declaration and the
    // last follows it.
    let mut stmts: Vec<_> = bws.scopes.stmt_scopes.iter().collect();
    stmts.sort_by_key(|(id, _)| {
        bws.source_map
            .stmt_source(**id)
            .and_then(|p| p.as_ref())
            .map(|p| p.start_in_body())
    });
    let first_scope = *stmts.first().expect("the body has statements").1;
    let last_scope = *stmts.last().expect("the body has statements").1;

    let before = resolve_name_in_body(
        db.db(),
        &map,
        func,
        &bws,
        first_scope,
        "r",
        Namespace::Value,
    );
    assert!(
        before
            .iter()
            .any(|r| matches!(r, ResolvedName::Member { .. })),
        "before its declaration, `r` is the field; got {before:?}"
    );
    assert!(
        !before.iter().any(|r| matches!(r, ResolvedName::Local(_))),
        "the local declared further down must not be in scope yet; got {before:?}"
    );

    let after = resolve_name_in_body(db.db(), &map, func, &bws, last_scope, "r", Namespace::Value);
    assert!(
        after.iter().any(|r| matches!(r, ResolvedName::Local(_))),
        "after its declaration, `r` is the local; got {after:?}"
    );
}

#[test]
fn java_callee_resolution_skips_a_field_of_the_same_name() {
    // JLS §6.5.7.1: an invocation's name is looked up among methods. A field of
    // the same name is not a candidate — and, because the tower returns at the
    // first step that yields anything, it must not end the walk either: the
    // method here is reached two steps later, through a static import.
    //
    // byte-buddy's `AbstractElementMatcherTest` declares `protected final
    // String startsWith` beside a statically imported `startsWith(String)`
    // matcher. The field won, so `startsWith(startsWith)` typed as `String`
    // and the enclosing `assertThat(…)` call read as inapplicable (J11002).
    let mut db = TestDb::new();
    db.add_java(
        "package lib; public class Helper { \
           public static String startsWith(String prefix) { return prefix; } }",
    );
    let (sf, _) = db.add_java(
        "package app; import static lib.Helper.startsWith; \
         public class T { \
           protected final String startsWith = \"p\"; \
           public String use() { return startsWith(startsWith); } \
         }",
    );
    db.seal_workspace();
    let func = func_loc(&db, sf, 1); // member 0 = the field, member 1 = `use`
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);
    let scope = innermost_block_scope(&bws);

    // As a *value*, the name is the class's own field.
    let as_value = resolve_name_in_body(
        db.db(),
        &map,
        func,
        &bws,
        scope,
        "startsWith",
        Namespace::Value,
    );
    assert!(
        as_value
            .iter()
            .all(|r| matches!(r, ResolvedName::Member { .. })),
        "as a value, `startsWith` is the field; got {as_value:?}"
    );
    let field_owner = match as_value.first() {
        Some(ResolvedName::Member { owner, .. }) => *owner,
        other => panic!("expected the field member, got {other:?}"),
    };

    // As a *callee*, it is the statically imported method — a different owner.
    let as_callee = resolve_callee_in_body(db.db(), &map, func, &bws, scope, "startsWith");
    assert!(
        !as_callee.is_empty(),
        "the statically imported method must be found"
    );
    assert!(
        as_callee.iter().all(|r| !matches!(
            r,
            ResolvedName::Member { owner, .. } if *owner == field_owner
        )),
        "the callee must not resolve to the field's owner; got {as_callee:?}"
    );
}

#[test]
fn a_type_variable_parameter_keys_by_its_erasure_not_its_letter() {
    // JLS §8.4.2: an override's signature is compared against the *erasure*
    // of the inherited one, so a parameter written as a type variable keys as
    // that variable's first bound (or `Object`) — not as the letter, and not
    // as whatever wildcard the two declarations happen to spell.
    //
    // The source and bytecode shape walks each erased on their own, and the
    // bytecode one did not do this: `ESTestCase.assertThat(T, Matcher<? super
    // T>)` (source) and Lucene's inherited `assertThat(T, Matcher<? extends
    // T>)` (bytecode) keyed differently, so neither shadowed the other, both
    // stayed applicable, and neither was more specific — a spurious J11006 on
    // each of elasticsearch's 109,150 call sites. One shared key function now
    // answers for both; this pins what it answers.
    use super::member_shape::{Substitution, bytecode_named_key, erased_param_key};
    use vlie_item_tree::{Name, TypeRef};
    let named = |n: &str| TypeRef::named([], Name::new(n));
    let subst = Substitution::default();
    let key = &bytecode_named_key;
    let mode = ParamKeys::Resolved;

    // An unbounded method type parameter erases to `Object`, whatever letter
    // it was written with.
    let t_unbounded: Vec<(&str, &[TypeRef])> = vec![("T", &[])];
    let u_unbounded: Vec<(&str, &[TypeRef])> = vec![("U", &[])];
    assert_eq!(
        erased_param_key(&named("T"), &t_unbounded, &[], &subst, mode, key),
        erased_param_key(&named("U"), &u_unbounded, &[], &subst, mode, key),
    );
    assert_eq!(
        erased_param_key(&named("T"), &t_unbounded, &[], &subst, mode, key).as_str(),
        "java.lang.Object",
    );

    // A bounded one erases to its first bound.
    let bounds = [named("Comparable")];
    let t_bounded: Vec<(&str, &[TypeRef])> = vec![("T", &bounds)];
    assert_eq!(
        erased_param_key(&named("T"), &t_bounded, &[], &subst, mode, key).as_str(),
        "Comparable",
    );

    // A name that is not a type variable of either list keys structurally.
    assert_eq!(
        erased_param_key(&named("Matcher"), &t_unbounded, &[], &subst, mode, key).as_str(),
        "Matcher",
    );
}

#[test]
fn a_class_parameter_keys_by_its_qualified_name() {
    // jackson's `CBORFactory.configure(CBORParser.Feature, boolean)` and the
    // `configure(JsonParser.Feature, boolean)` it inherits name two classes
    // whose simple names agree; keyed by the simple name, the first hid the
    // second, and javac hides only an override (JLS 8.4.8).
    use super::member_shape::{Substitution, bytecode_named_key, erased_param_key};
    use vlie_item_tree::{Name, TypeRef};
    let nested =
        |outer: &str| TypeRef::named([Name::new("p"), Name::new(outer)], Name::new("Feature"));
    let subst = Substitution::default();
    let mode = ParamKeys::Resolved;
    let parser = erased_param_key(
        &nested("JsonParser"),
        &[],
        &[],
        &subst,
        mode,
        &bytecode_named_key,
    );
    let cbor = erased_param_key(
        &nested("CBORParser"),
        &[],
        &[],
        &subst,
        mode,
        &bytecode_named_key,
    );
    assert_eq!(parser.as_str(), "p.JsonParser.Feature");
    assert_ne!(parser, cbor);
}

#[test]
fn enclosing_class_members_shadows_an_override_whose_type_variable_is_spelled_differently() {
    // JLS §8.4.2: an override's signature is compared against the *erasure*
    // of the inherited one, so a parameter written as the method's own type
    // variable keys as that variable's first bound (or `Object`) — not as the
    // letter, and not as whatever wildcard the two happen to spell.
    //
    // Keying by the letter made a subclass's `assertThat(T, Matcher<? super
    // T>)` and the inherited `assertThat(U, Matcher<? extends U>)` two
    // different shapes: neither shadowed the other, both stayed applicable,
    // and neither was more specific — a spurious J11006 on every call site.
    // Elasticsearch has 109,150 of them (`ESTestCase` over Lucene's
    // `LuceneTestCase`), and the real pair straddles the source/bytecode
    // boundary, where only the source half erased. This pins the shared rule;
    // the bytecode half is corpus-verified, since `TestDb` cannot declare a
    // `DeclOrigin::Bytecode` type.
    let (mut db, sf) = TestDb::single_java(
        "class Matcher<X> {} \
         class Base { <U> void check(U actual, Matcher<? extends U> m) {} } \
         class Derived extends Base { \
             <T> void check(T actual, Matcher<? super T> m) {} \
             void run() { int y = 1; } \
         }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(2), 1);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let result = resolve_callee_in_body(db.db(), &map, func, &bws, bws.scopes.root, "check");
    assert_eq!(
        result.len(),
        1,
        "Derived's own check must shadow the inherited one of the same erasure, got {result:?}"
    );
}

/// The type the file's `index`-th top-level class declares.
fn top_level_type(db: &TestDb, sf: vlie_salsa::SourceFile, index: u32) -> TypeId<'_> {
    TypeId::new(
        db.db(),
        DeclOrigin::Source(sf.file_id(db.db())),
        vlie_declaration_index::compute_fqn(
            sf.file_id(db.db()),
            vlie_item_tree::queries::item_tree(db.db(), sf),
            &ItemLoc::top_level(index),
        ),
    )
}

#[test]
fn member_closure_deeper_concrete_superclass_method_evicts_interface_method() {
    // JLS 8.4.8: `Root.run()`, a concrete public method `Derived` inherits
    // two levels down through `Base`, overrides `I.run()`, which `Derived`
    // reaches one level down, so the interface method claimed first leaves
    // the closure.
    let (mut db, sf) = TestDb::single_java(
        "interface I { void run(); } \
         class Root { public void run() {} } \
         class Base extends Root {} \
         class Derived extends Base implements I {}",
    );
    db.seal_workspace();
    let root = top_level_type(&db, sf, 1);
    let derived = top_level_type(&db, sf, 3);

    let result = members_over_type_closure(db.db(), derived, "run", sf.file_id(db.db()));
    assert!(
        matches!(result.as_slice(), [ResolvedName::Member { owner, .. }] if *owner == root),
        "expected Root's run alone, got {result:?}"
    );
}

#[test]
fn member_closure_same_level_concrete_superclass_method_keeps_out_interface_method() {
    // JLS 8.4.8: `Root.run()` and `I.run()` are both one level above
    // `Derived`; the concrete superclass method keeps the interface method
    // of its shape out of the closure.
    let (mut db, sf) = TestDb::single_java(
        "interface I { void run(); } \
         class Root { public void run() {} } \
         class Derived extends Root implements I {}",
    );
    db.seal_workspace();
    let root = top_level_type(&db, sf, 1);
    let derived = top_level_type(&db, sf, 2);

    let file = sf.file_id(db.db());
    let first = members_over_type_closure(db.db(), derived, "run", file);
    assert!(
        matches!(first.as_slice(), [ResolvedName::Member { owner, .. }] if *owner == root),
        "expected Root's run alone, got {first:?}"
    );
    // The memoized closure answers a second lookup with the same members.
    let second = members_over_type_closure(db.db(), derived, "run", file);
    assert_eq!(first, second);
}

#[test]
fn member_closure_generic_local_class_method_overrides_its_erased_inherited_one() {
    // JLS 8.4.2, 8.4.8.1: a local class's `m(U)`, with `U extends Number`,
    // erases to `m(Number)` and overrides the inherited `Base.m(Number)`, so
    // the closure holds the override alone. Keying `U` without the local
    // class's own type parameters left both, a spurious overload pair.
    let (mut db, sf) = TestDb::single_java(
        "class Base { void m(Number n) {} } \
         class A { void f() { class L<U extends Number> extends Base { void m(U u) {} } } }",
    );
    db.seal_workspace();
    let file = sf.file_id(db.db());
    let func = FunctionLoc::of_member(db.db(), file, ItemLoc::top_level(1), 0);
    let bws = function_body(db.db(), func);
    let local =
        vlie_hir_queries::local_class_type_id(db.db(), &bws.body, func, 0).expect("the local class L");
    let result = members_over_type_closure(db.db(), local, "m", file);
    assert!(
        matches!(result.as_slice(), [ResolvedName::Member { owner, .. }] if *owner == local),
        "expected L's m alone, got {result:?}"
    );
}

#[test]
fn member_closure_judges_access_from_the_package_of_the_file_read_from() {
    // JLS 6.6.1: a package-private method is accessible from another file
    // of its package and from no file of another package. The closure takes
    // the package from the file it reads from, so no caller can pass one
    // that disagrees with the file.
    let mut db = TestDb::new();
    let (owner_file, _) = db.add_file_at(
        "src/p/A.java",
        "package p; public class A { void m() {} }",
        vlie_core::Language::Java,
    );
    let (same, _) = db.add_file_at(
        "src/p/B.java",
        "package p; class B {}",
        vlie_core::Language::Java,
    );
    let (other, _) = db.add_file_at(
        "src/q/C.java",
        "package q; class C {}",
        vlie_core::Language::Java,
    );
    db.seal_workspace();
    let a = top_level_type(&db, owner_file, 0);
    let from_same = members_over_type_closure(db.db(), a, "m", same.file_id(db.db()));
    assert_eq!(from_same.len(), 1, "visible from p, got {from_same:?}");
    let from_other = members_over_type_closure(db.db(), a, "m", other.file_id(db.db()));
    assert!(from_other.is_empty(), "hidden from q, got {from_other:?}");
}

// ── per-scope resolution and enumeration ─────────────────────────────

/// The scope a body's statement `index` is lowered in.
fn scope_of_stmt<'db>(bws: &vlie_hir_queries::BodyWithSourceMap<'db>, index: usize) -> ScopeIdx<'db> {
    let (stmt, _) = bws.body.stmts.iter().nth(index).expect("the statement");
    bws.scopes.stmt_scopes[&stmt]
}

#[test]
fn every_local_of_a_long_declaration_chain_resolves_to_its_own_binding() {
    use std::fmt::Write;

    // Each Java local opens a scope of its own (JLS 6.3), so a method of
    // many locals nests that many scopes: a name declared at the top
    // resolves from the bottom, and a name declared later is out of scope
    // above its declaration.
    const LOCALS: usize = 2_000;
    let mut text = String::from("class A { void m() {\n");
    for i in 0..LOCALS {
        writeln!(text, "int v{i} = {i};").unwrap();
    }
    text.push_str("} }");
    let (mut db, sf) = TestDb::single_java(&text);
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);
    let innermost = innermost_block_scope(&bws);
    let first = scope_of_stmt(&bws, 0);
    for i in 0..LOCALS {
        let name = format!("v{i}");
        let found = resolve_name_in_body(
            db.db(),
            &map,
            func,
            &bws,
            innermost,
            &name,
            Namespace::Value,
        );
        let [ResolvedName::Local(binding)] = found.as_slice() else {
            panic!("{name} from the innermost scope: {found:?}");
        };
        assert_eq!(bws.body.bindings[*binding].name, name);
        if i > 0 {
            let above =
                resolve_name_in_body(db.db(), &map, func, &bws, first, &name, Namespace::Value);
            assert!(above.is_empty(), "{name} above its declaration: {above:?}");
        }
    }
}

#[test]
fn a_kotlin_class_initializer_resolves_its_constructor_parameters_and_properties() {
    // A property initializer and an init block run in the class's
    // initialization, where the primary constructor's parameters are in
    // scope, and no member function's local is.
    let (mut db, sf) = TestDb::single_kotlin(
        "class C(given: Int) {\n    fun m() { val local = 1 }\n    \
         val p: Int = given\n    init { val q = p }\n}",
    );
    db.seal_workspace();
    let file = sf.file_id(db.db());
    let init = FunctionLoc::class_init(db.db(), file, ItemLoc::top_level(0));
    let bws = function_body(db.db(), init);
    let map = file_import_map(db.db(), sf);
    let scope = innermost_block_scope(&bws);
    let given = resolve_name_in_body(db.db(), &map, init, &bws, scope, "given", Namespace::Value);
    assert!(
        matches!(given.as_slice(), [ResolvedName::Local(_)]),
        "the constructor parameter, got {given:?}"
    );
    let local = resolve_name_in_body(db.db(), &map, init, &bws, scope, "local", Namespace::Value);
    assert!(
        local.is_empty(),
        "m's local is not in the initializer: {local:?}"
    );
    let names: Vec<_> = visible_names_at(db.db(), init, scope, Namespace::Value, None)
        .into_iter()
        .filter(|c| matches!(c.kind, CompletionCandidateKind::Local(_)))
        .map(|c| c.name)
        .collect();
    assert!(names.iter().any(|n| n == "given"), "{names:?}");
    assert!(!names.iter().any(|n| n == "local"), "{names:?}");
}

#[test]
fn a_kotlin_script_extension_function_reaches_its_receivers_members() {
    // A script is Kotlin: inside `fun Foo.use()` a bare name reaches the
    // extension receiver's members (step 2), and it lists them as visible.
    let mut db = TestDb::new();
    db.add_kotlin("class Foo { val secret: Int = 0 }");
    let (sf, _) = db.add_file_lang(
        "fun Foo.use() { val x = secret }",
        vlie_core::Language::KotlinScript,
    );
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);
    let scope = innermost_block_scope(&bws);
    let found = resolve_name_in_body(db.db(), &map, func, &bws, scope, "secret", Namespace::Value);
    assert!(
        matches!(found.as_slice(), [ResolvedName::Extension { .. }]),
        "the receiver's property, got {found:?}"
    );
    let visible = visible_names_at(db.db(), func, scope, Namespace::Value, Some("sec"));
    assert!(
        visible
            .iter()
            .any(|c| c.name == "secret"
                && matches!(c.kind, CompletionCandidateKind::Extension { .. })),
        "{visible:?}"
    );
}

#[test]
fn a_kotlin_script_calls_its_own_top_level_function() {
    let mut db = TestDb::new();
    let (sf, _) = db.add_file_lang(
        "fun helper(): Int = 1\nfun main() { val x = helper() }",
        vlie_core::Language::KotlinScript,
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(1), 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);
    let found = resolve_callee_in_body(db.db(), &map, func, &bws, bws.scopes.root, "helper");
    assert!(
        matches!(found.as_slice(), [ResolvedName::TopLevelFn { .. }]),
        "the script's own top-level function, got {found:?}"
    );
}

#[test]
fn a_value_import_does_not_hide_a_type_of_the_same_name() {
    // A name another namespace claims first leaves the candidate of the
    // namespace asked for in place: the static field `Item` is no type, so
    // the type `Item` the star import brings in stays visible as one.
    let mut db = TestDb::new();
    db.add_java("package a; public class Consts { public static int Item; }");
    db.add_java("package b; public class Item {}");
    let (sf, _) = db
        .add_java("package c; import static a.Consts.Item; import b.*; class User { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let types = visible_names_at(
        db.db(),
        func,
        bws.scopes.root,
        Namespace::Type,
        Some("Item"),
    );
    assert!(
        types
            .iter()
            .any(|c| c.name == "Item" && matches!(c.kind, CompletionCandidateKind::Type(_))),
        "{types:?}"
    );
    let values = visible_names_at(
        db.db(),
        func,
        bws.scopes.root,
        Namespace::Value,
        Some("Item"),
    );
    assert!(
        values
            .iter()
            .any(|c| c.name == "Item" && matches!(c.kind, CompletionCandidateKind::Member { .. })),
        "{values:?}"
    );
}

#[test]
fn kotlin_lists_no_file_facade_as_a_type_and_java_does() {
    // A Kotlin file facade is a class only to Java (REQ-9913).
    let mut db = TestDb::new();
    let (kotlin, _) = db.add_kotlin("package p\nfun util() {}\nclass K { fun m() {} }");
    let (java, _) = db.add_java("package p; class J { void m() {} }");
    db.seal_workspace();
    let facade = |db: &TestDb, sf| {
        let func = func_loc(db, sf, 0);
        let bws = function_body(db.db(), func);
        visible_names_at(db.db(), func, bws.scopes.root, Namespace::Type, None)
            .into_iter()
            .filter(|c| match c.kind {
                CompletionCandidateKind::Type(t) => {
                    vlie_declaration_index::type_decl(db.db(), t).is_kotlin_file_facade(db.db())
                }
                _ => false,
            })
            .count()
    };
    assert_eq!(facade(&db, java), 1, "Java sees the facade");
    assert_eq!(facade(&db, kotlin), 0, "Kotlin doesn't");
}

#[test]
fn an_anonymous_class_method_sees_the_locals_it_captures() {
    // JLS 15.9.5: a method of an anonymous class sees the creating method's
    // locals in scope where the class is created, and no later one.
    let (mut db, sf) = TestDb::single_java(
        "interface R { void run(); }\nclass A { void f(int given) { int outer = 1; \
         R r = new R() { public void run() { int inner = 2; } }; int later = 3; } }",
    );
    db.seal_workspace();
    let file = sf.file_id(db.db());
    let creator = FunctionLoc::of_member(db.db(), file, ItemLoc::top_level(1), 0);
    let run = vlie_hir_queries::inner_class_bodies(db.db(), creator, vlie_hir_queries::InnerClass::Anonymous(0))
        .into_iter()
        .next()
        .expect("run");
    let bws = function_body(db.db(), run);
    let scope = innermost_block_scope(&bws);
    let visible = visible_names_at(db.db(), run, scope, Namespace::Value, None);
    let captured: Vec<_> = visible
        .iter()
        .filter(|c| {
            matches!(c.kind, CompletionCandidateKind::Captured { owner, .. } if owner == creator)
        })
        .map(|c| c.name.as_str())
        .collect();
    assert!(
        captured.contains(&"outer") && captured.contains(&"given"),
        "{visible:?}"
    );
    assert!(!captured.contains(&"later"), "{visible:?}");
    assert!(
        visible
            .iter()
            .any(|c| c.name == "inner" && matches!(c.kind, CompletionCandidateKind::Local(_))),
        "{visible:?}"
    );
}

#[test]
fn script_owned_names_resolve_and_are_visible() {
    let mut db = TestDb::new();
    let (sf, _) = db.add_file_lang(
        "val seed = 1\nfun helper() = seed\nfun read() = helper()",
        vlie_core::Language::KotlinScript,
    );
    db.seal_workspace();
    let file = sf.file_id(db.db());
    let imports = file_import_map(db.db(), sf);
    for (name, item_index, expected) in [
        (
            "seed",
            0,
            ResolvedName::ScriptProperty {
                file,
                item_index: 0,
            },
        ),
        (
            "helper",
            1,
            ResolvedName::TopLevelFn {
                file,
                item_index: 1,
            },
        ),
    ] {
        let func = FunctionLoc::of_member(db.db(), file, ItemLoc::top_level(item_index + 1), 0);
        let body = function_body(db.db(), func);
        let scope = body.scopes.root;
        let found = resolve_name_in_body(
            db.db(),
            &imports,
            func,
            &body,
            scope,
            name,
            Namespace::Value,
        );
        assert_eq!(found.as_slice(), &[expected], "{name}");
        let visible = visible_names_at(db.db(), func, scope, Namespace::Value, Some(name));
        assert_eq!(visible.len(), 1, "{name}: {visible:?}");
        assert_eq!(
            visible[0].kind,
            CompletionCandidateKind::TopLevel { file, item_index }
        );
    }
}

#[test]
fn visible_names_follow_the_class_layer_before_captured_locals() {
    let (mut db, sf) = TestDb::single_java(
        "class Base { int inherited; } class A { void f(int own, int inherited) { \
         Base b = new Base() { int own; void run() { } }; } }",
    );
    db.seal_workspace();
    let creator = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(1), 0);
    let run = vlie_hir_queries::inner_class_bodies(db.db(), creator, vlie_hir_queries::InnerClass::Anonymous(0))[0];
    let body = function_body(db.db(), run);
    let scope = body.scopes.root;
    let map = file_import_map(db.db(), sf);
    for name in ["own", "inherited"] {
        let lookup = resolve_name_in_body(db.db(), &map, run, &body, scope, name, Namespace::Value);
        let [
            ResolvedName::Member {
                owner,
                member_index,
            },
        ] = lookup.as_slice()
        else {
            panic!("{name}: {lookup:?}");
        };
        let visible = visible_names_at(db.db(), run, scope, Namespace::Value, Some(name));
        assert_eq!(visible.len(), 1, "{name}: {visible:?}");
        assert_eq!(
            visible[0].kind,
            CompletionCandidateKind::Member {
                owner: *owner,
                member_index: *member_index
            }
        );
    }
}

#[test]
fn inaccessible_receivers_and_instance_imports_leave_visible_names_unclaimed() {
    let mut db = TestDb::new();
    db.add_kotlin("class Box { private val value: Int = 1 }");
    let extension = db.add_kotlin("fun Box.use() {}").0;
    let kt = db
        .add_kotlin("class Host { val value = 2; fun Box.use() {} }")
        .0;
    db.add_java("package p; public class A { public int value; public static int good; }");
    db.add_java("package p; public class B { public static int value; }");
    let java = db
        .add_java("import static p.A.*; import static p.B.*; class C { void f() {} }")
        .0;
    db.seal_workspace();
    let func = func_loc(&db, extension, 0);
    let scope = function_body(db.db(), func).scopes.root;
    assert!(visible_names_at(db.db(), func, scope, Namespace::Value, Some("value")).is_empty());
    for (sf, index, expected) in [(kt, 1, "Host"), (java, 0, "B")] {
        let func = func_loc(&db, sf, index);
        let scope = function_body(db.db(), func).scopes.root;
        let visible = visible_names_at(db.db(), func, scope, Namespace::Value, Some("value"));
        assert_eq!(visible.len(), 1, "{expected}: {visible:?}");
        let CompletionCandidateKind::Member { owner, .. } = visible[0].kind else {
            panic!("{expected}: {visible:?}");
        };
        assert_eq!(owner.fqn(db.db()).class_path.join("."), expected);
    }
}

#[test]
fn kotlin_visible_types_list_builtins_ahead_of_default_imports() {
    // A builtin needs no class file, and `java.lang.String` is imported by
    // default after `kotlin.*`, so it must not claim `String`.
    let jdk = vlie_binary_archives::jdk_jar_entry();
    let mut db = TestDb::new();
    if let Some(jdk) = jdk {
        let cp = vlie_salsa::ClasspathInput::new(db.db(), Arc::from(std::slice::from_ref(jdk)));
        db.db_mut().set_classpath(cp);
    }
    let sf = db.add_kotlin("fun f() {}").0;
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let scope = function_body(db.db(), func).scopes.root;
    for name in ["String", "Int", "List"] {
        let visible = visible_names_at(db.db(), func, scope, Namespace::Type, Some(name));
        let types: Vec<_> = visible.iter().filter(|c| c.name == name).collect();
        let [candidate] = types.as_slice() else {
            panic!("{name}: {visible:?}")
        };
        let CompletionCandidateKind::Type(t) = candidate.kind else {
            panic!("{name}: {visible:?}")
        };
        assert_eq!(
            Some(t),
            vlie_declaration_index::kotlin_builtin_type_id(db.db(), name),
            "{name}"
        );
        assert!(
            t.fqn(db.db()).package.starts_with("kotlin"),
            "{name}: {:?}",
            t.fqn(db.db())
        );
    }
    if jdk.is_none() {
        vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
    }
}

/// The class `name` names in `file`, by name resolution and by completion,
/// which must agree.
fn resolved_and_offered_type<'db>(
    db: &'db TestDb,
    file: vlie_salsa::SourceFile,
    name: &str,
) -> Option<TypeId<'db>> {
    let func = func_loc(db, file, 0);
    let scope = function_body(db.db(), func).scopes.root;
    let map = file_import_map(db.db(), file);
    let id = file.file_id(db.db());
    let resolved = resolve_name_in_class(db.db(), &map, id, &[], name, Namespace::Type);
    let offered: Vec<_> = visible_names_at(db.db(), func, scope, Namespace::Type, Some(name))
        .into_iter()
        .filter(|candidate| candidate.name == name)
        .map(|candidate| candidate.kind)
        .collect();
    let [ResolvedName::Type(class)] = resolved.as_slice() else {
        panic!("{name}: {resolved:?}")
    };
    assert_eq!(offered, [CompletionCandidateKind::Type(*class)], "{name}");
    Some(*class)
}

#[test]
fn kotlin_modeled_default_named_imports_outrank_a_star_import() {
    // No standard library declares the builtins.
    let mut db = TestDb::new();
    let q = db
        .add_kotlin("package q\ninterface List\ninterface Sequence")
        .0;
    let file = db.add_kotlin("import q.*\nfun f() {}").0;
    db.seal_workspace();
    assert_eq!(
        resolved_and_offered_type(&db, file, "List"),
        vlie_declaration_index::kotlin_builtin_type_id(db.db(), "List")
    );
    // A builtin no default import names loses to the star import.
    let sequence = resolved_and_offered_type(&db, file, "Sequence").unwrap();
    assert_eq!(
        sequence.origin(db.db()),
        DeclOrigin::Source(q.file_id(db.db()))
    );
}

#[test]
fn kotlin_default_named_imports_bring_in_only_visible_declarations() {
    let mut db = TestDb::new();
    let q = db.add_kotlin("package q\ninterface List\ninterface Set").0;
    let builtins = db
        .add_kotlin("package kotlin.collections\ninterface List\nprivate interface Set")
        .0;
    let file = db.add_kotlin("import q.*\nfun f() {}").0;
    db.seal_workspace();
    for (name, declaring) in [("List", builtins), ("Set", q)] {
        let class = resolved_and_offered_type(&db, file, name).unwrap();
        assert_eq!(
            class.origin(db.db()),
            DeclOrigin::Source(declaring.file_id(db.db())),
            "{name}"
        );
    }
}

#[test]
fn module_import_lists_jdk_types_below_explicit_imports() {
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let mut db = TestDb::new();
    let cp = vlie_salsa::ClasspathInput::new(db.db(), Arc::from(std::slice::from_ref(jdk)));
    db.db_mut().set_classpath(cp);
    db.add_java("package p; public class List {}");
    let base = db
        .add_java("import module java.base; class A { void f() {} }")
        .0;
    let shadow = db
        .add_java("import module java.base; import p.List; class B { void f() {} }")
        .0;
    db.seal_workspace();
    for (sf, expected) in [(base, "java.util"), (shadow, "p")] {
        let func = func_loc(&db, sf, 0);
        let body = function_body(db.db(), func);
        let scope = body.scopes.root;
        let visible = visible_names_at(db.db(), func, scope, Namespace::Type, Some("List"));
        let types: Vec<_> = visible.iter().filter(|c| c.name == "List").collect();
        assert_eq!(types.len(), 1, "{expected}: {types:?}");
        let CompletionCandidateKind::Type(t) = types[0].kind else {
            panic!("{types:?}")
        };
        assert_eq!(t.fqn(db.db()).package.as_str(), expected);
    }
}

#[test]
fn overridden_kotlin_property_shadows_supertype_in_member_closure() {
    let mut db = TestDb::new();
    let sf = db
        .add_kotlin(
            "package q\n\
             open class A { open val f: (String) -> Any = { it } }\n\
             class B : A() {\n\
                 override val f: (Any) -> String = { it.toString() }\n\
                 fun use(): String = f(\"x\")\n\
             }\n",
        )
        .0;
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(1), 1);
    let body = function_body(db.db(), func);
    let map = crate::import_map::file_import_map(db.db(), sf);
    let found = crate::resolve_name_in_body(
        db.db(),
        &map,
        func,
        &body,
        body.scopes.root,
        "f",
        Namespace::Value,
        &crate::WrittenFacts,
    );
    let [ResolvedName::Member { owner, .. }] = found.as_slice() else {
        panic!("expected only overriding property B.f, got {found:?}");
    };
    assert_eq!(
        owner.fqn(db.db()).class_path.last().map(|s| s.as_str()),
        Some("B"),
        "expected B.f to shadow A.f, got {found:?}"
    );
}

#[test]
fn kotlin_api_version_hides_callables_even_without_visibility_and_not_from_java() {
    use std::collections::BTreeMap;
    use vlie_core::KotlinVersion;
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};

    let mut db = TestDb::new();
    let (kt_sf, kt_id) = db.add_kotlin(
        "package p\n\
         class Api {\n\
             @SinceKotlin(\"2.1\")\n\
             fun future(): Int = 1\n\
             fun call(): Int = future()\n\
         }\n",
    );
    let (java_sf, java_id) = db.add_java(
        "package p;\n\
         class JavaCaller {\n\
             int call(Api api) { return api.future(); }\n\
         }\n",
    );
    let versions = vlie_salsa::LanguageVersions::new(
        db.db(),
        BTreeMap::new(),
        vlie_core::TargetVersions {
            kotlin: KotlinVersion::V2_2,
            ..vlie_core::TargetVersions::default()
        },
    );
    db.db_mut().set_language_versions(versions);
    let comp_id = CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let mut by_file = BTreeMap::new();
    by_file.insert(kt_id, comp_id.clone());
    by_file.insert(java_id, comp_id.clone());
    let mut compilations = BTreeMap::new();
    compilations.insert(
        comp_id,
        Compilation {
            kotlinc: Some(Arc::new(KotlincOptions::parse(&[
                "-api-version=2.0".to_string()
            ]))),
            ..Compilation::default()
        },
    );
    let comps = FileCompilations::new(db.db(), by_file, compilations);
    db.db_mut().set_file_compilations(comps);
    db.seal_workspace();

    // Kotlin reader at -api-version 2.0: `future` is hidden even in `_any`
    // (visibility-recovery) lookup so it is never reported as K04002.
    let kt_func = FunctionLoc::of_member(db.db(), kt_id, ItemLoc::top_level(0), 1);
    let kt_body = function_body(db.db(), kt_func);
    let kt_map = file_import_map(db.db(), kt_sf);
    assert!(
        resolve_name_in_body_any(
            db.db(),
            &kt_map,
            kt_func,
            &kt_body,
            kt_body.scopes.root,
            "future",
            Namespace::Value,
        )
        .is_empty()
    );

    // Java reader in the same compilation ignores `@SinceKotlin`.
    let api_tid = vlie_declaration_index::resolve_type_id_from(db.db(), java_id, "p", "Api").unwrap();
    let java_members = members_over_type_closure(db.db(), api_tid, "future", java_id);
    assert_eq!(java_members.len(), 1);
    assert!(is_kotlin_callable_available(
        db.db(),
        &java_members[0],
        java_id
    ));
    let _ = java_sf;
}

#[test]
fn cyclic_parent_local_index_in_body_scopes_terminates() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_java("class Host { void f() {} }");
    db.seal_workspace();

    let a = TypeId::new(
        db.db(),
        DeclOrigin::Source(file_id),
        vlie_salsa::FqName::new(
            SmolStr::new_static(""),
            Box::new([SmolStr::new_static("A")]),
        ),
    );
    let b = TypeId::new(
        db.db(),
        DeclOrigin::Source(file_id),
        vlie_salsa::FqName::new(
            SmolStr::new_static(""),
            Box::new([SmolStr::new_static("B")]),
        ),
    );

    // Two-node cycle A -> B -> A must terminate with [B].
    let two_cycle =
        crate::hierarchy::collect_body_scope_chain(
            a,
            |cur| {
                if cur == a { Some(b) } else { Some(a) }
            },
        );
    assert_eq!(two_cycle, vec![b]);

    // Self-cycle A -> A must terminate immediately with [].
    let self_cycle = crate::hierarchy::collect_body_scope_chain(a, |_| Some(a));
    assert!(self_cycle.is_empty());
}

#[test]
fn kotlin_local_class_override_with_mapped_param_shadows_java_supertype() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public final class String {}");
    db.add_java("package p; public interface Greeter { void greet(String s); }");
    let (kt_sf, kt_file) = db.add_kotlin(
        "package p\n\
         fun test() {\n\
             class LocalGreeter : Greeter {\n\
                 override fun greet(s: String) {}\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let func = func_loc(&db, kt_sf, 0);
    let body = function_body(db.db(), func);
    let local_tid =
        vlie_hir_queries::local_class_type_id(db.db(), &body.body, func, 0).expect("LocalGreeter TypeId");
    let found = members_over_type_closure(db.db(), local_tid, "greet", kt_file);
    assert_eq!(
        found.len(),
        1,
        "Kotlin local override greet(String) must shadow Java Greeter.greet(String): {found:?}"
    );
    assert!(
        matches!(found[0], ResolvedName::Member { owner, .. } if owner == local_tid),
        "winning greet must belong to LocalGreeter, got {found:?}"
    );
}

#[test]
fn visible_names_static_star_import_excludes_same_file_private_and_cross_package_protected() {
    let mut db = TestDb::new();
    db.add_java(
        "package lib;\n\
         public class Lib {\n\
             protected static int PROT = 1;\n\
             public static int PUB = 2;\n\
         }\n",
    );
    let (sf, _) = db.add_java(
        "package app;\n\
         import static app.Host.*;\n\
         import static lib.Lib.*;\n\
         class Host {\n\
             private static int SECRET = 1;\n\
             public static int OPEN = 2;\n\
         }\n\
         class Use { void m() {} }\n",
    );
    db.seal_workspace();

    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(1), 0);
    let body = function_body(db.db(), func);
    let names: Vec<SmolStr> =
        visible_names_at(db.db(), func, body.scopes.root, Namespace::Value, None)
            .into_iter()
            .map(|c| c.name)
            .collect();
    assert!(names.iter().any(|n| n == "OPEN"), "{names:?}");
    assert!(names.iter().any(|n| n == "PUB"), "{names:?}");
    assert!(
        !names.iter().any(|n| n == "SECRET"),
        "same-file private static member must not appear via static star import: {names:?}"
    );
    assert!(
        !names.iter().any(|n| n == "PROT"),
        "cross-package protected static member must not appear via static star import: {names:?}"
    );
}

#[test]
fn visible_names_diamond_hiding_uses_exact_path_intersection() {
    let mut db = TestDb::new();
    // Case 1: `Top { A, B }`, `Left extends Top { A }`, `Right extends Top { B }`,
    // `Bottom extends Left, Right` -> neither `A` nor `B` uniquely offered.
    db.add_java(
        "package d1;\n\
         public interface Top { interface A {} interface B {} }\n\
         public interface Left extends Top { interface A {} }\n\
         public interface Right extends Top { interface B {} }\n\
         public interface Bottom extends Left, Right {}\n",
    );
    let (use1, _) = db.add_java(
        "package u1;\n\
         import static d1.Bottom.*;\n\
         class Use { void m() {} }\n",
    );

    // Case 2: `Top { X }`, `Base implements Top { private static class X {} }`,
    // `Right extends Top { interface Y {} }`, `Sub extends Base implements Right`
    // -> `Top.X` IS uniquely offered via `Right`.
    db.add_java(
        "package d2;\n\
         public interface Top { interface X {} }\n\
         public class Base implements Top { private static class X {} }\n\
         public interface Right extends Top { interface Y {} }\n\
         public class Sub extends Base implements Right {}\n",
    );
    let (use2, _) = db.add_java(
        "package u2;\n\
         import static d2.Sub.*;\n\
         class Use { void m() {} }\n",
    );

    // Case 3: Field diamond (`Left` private static int X, `Right` int Y,
    // `Top` int X) -> `Top.X` IS uniquely visible via `Right` (both in static
    // star import and in local-class capture shadowing).
    db.add_java(
        "package d3;\n\
         public interface Top { int X = 1; }\n\
         public class Left implements Top { private static int X = 2; }\n\
         public interface Right extends Top { int Y = 3; }\n\
         public class Sub extends Left implements Right {}\n",
    );
    let (use3, _) = db.add_java(
        "package u3;\n\
         import static d3.Sub.*;\n\
         class Use { void m() {} }\n",
    );
    let (use3_local, _) = db.add_java(
        "package u3l;\n\
         import d3.Left;\n\
         import d3.Right;\n\
         class Host {\n\
             void outer() {\n\
                 int X = 99;\n\
                 class Local extends Left implements Right {\n\
                     int read() { return X; }\n\
                 }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db_ref = db.db();

    // Verify Case 1: neither A nor B is uniquely offered.
    let f1 = FunctionLoc::of_member(db_ref, use1.file_id(db_ref), ItemLoc::top_level(0), 0);
    let b1 = function_body(db_ref, f1);
    let types1: Vec<SmolStr> = visible_names_at(db_ref, f1, b1.scopes.root, Namespace::Type, None)
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert!(
        !types1.iter().any(|n| n == "A"),
        "A is ambiguous across Left.A and Top.A via Right: {types1:?}"
    );
    assert!(
        !types1.iter().any(|n| n == "B"),
        "B is ambiguous across Right.B and Top.B via Left: {types1:?}"
    );

    // Verify Case 2: Top.X IS uniquely offered via Right (alongside Right.Y).
    let f2 = FunctionLoc::of_member(db_ref, use2.file_id(db_ref), ItemLoc::top_level(0), 0);
    let b2 = function_body(db_ref, f2);
    let cands2 = visible_names_at(db_ref, f2, b2.scopes.root, Namespace::Type, None);
    let x2 = cands2
        .iter()
        .find(|c| c.name == "X")
        .expect("Top.X must be uniquely offered via Right");
    match x2.kind {
        CompletionCandidateKind::Type(tid) => {
            assert_eq!(tid.fqn(db_ref).display(), "d2.Top.X");
        }
        ref other => panic!("expected Type(d2.Top.X), got {other:?}"),
    }
    assert!(cands2.iter().any(|c| c.name == "Y"));

    // Verify Case 3a: static star import offers Top.X via Right.
    let f3 = FunctionLoc::of_member(db_ref, use3.file_id(db_ref), ItemLoc::top_level(0), 0);
    let b3 = function_body(db_ref, f3);
    let cands3 = visible_names_at(db_ref, f3, b3.scopes.root, Namespace::Value, None);
    let x3 = cands3
        .iter()
        .find(|c| c.name == "X")
        .expect("d3.Top.X must be visible via Right in static star import");
    match x3.kind {
        CompletionCandidateKind::Member { owner, .. } => {
            assert_eq!(owner.fqn(db_ref).display(), "d3.Top");
        }
        ref other => panic!("expected Member on d3.Top, got {other:?}"),
    }

    // Verify Case 3b: local class `collect_layer_variable_members` resolves X to
    // `d3.Top.X` (shadowing captured local `int X = 99`).
    let outer_f =
        FunctionLoc::of_member(db_ref, use3_local.file_id(db_ref), ItemLoc::top_level(0), 0);
    let local_read = outer_f.child(
        db_ref,
        vlie_hir_queries::InnerStep {
            class: vlie_hir_queries::InnerClass::Local(0),
            member: vlie_hir_queries::InnerMember::Method(0),
        },
    );
    let local_body = function_body(db_ref, local_read);
    let cands3l = visible_names_at(
        db_ref,
        local_read,
        local_body.scopes.root,
        Namespace::Value,
        None,
    );
    let x3l = cands3l
        .iter()
        .find(|c| c.name == "X")
        .expect("X must be visible in Local.read");
    match x3l.kind {
        CompletionCandidateKind::Member { owner, .. } => {
            assert_eq!(owner.fqn(db_ref).display(), "d3.Top");
        }
        ref other => panic!("expected Member on d3.Top shadowing captured local, got {other:?}"),
    }
}
