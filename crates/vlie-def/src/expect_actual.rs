// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Multiplatform declaration matching across the directed source-set graph.
//! Without a build graph, matching still checks declaration signatures.

use std::sync::Arc;

use rustc_hash::FxHashSet;

use smol_str::SmolStr;
use vlie_common::FileId;
use vlie_common::kmp::{SourceSet, SourceSetKind, classify_source_set};
use vlie_salsa::{CompilationId, Db};

use crate::item_tree::{ImportItem, Item, MemberItem, Modifiers, Name, TypeRef};
use crate::queries::item_tree;

/// The declaration kind of an `expect`/`actual` entry — a match requires the
/// kinds to agree (an `expect fun` is not satisfied by an `actual class`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExpectActualKind {
    Class,
    Function,
    Property,
}

/// One `expect` or `actual` top-level declaration found in the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectActualDecl {
    /// Compilation that owns the declaration.
    pub compilation: Option<CompilationId>,
    /// All source sets this declaration refines.
    pub ancestors: Arc<[CompilationId]>,
    /// Enclosing classes, from outermost to innermost.
    pub owners: Vec<SmolStr>,
    signature: Signature,
    is_alias: bool,
    /// Dotted package (empty for the default package).
    pub package: SmolStr,
    /// Simple declaration name.
    pub name: SmolStr,
    pub kind: ExpectActualKind,
    pub file: FileId,
    /// The declaration node's id in `file`.
    pub ast_id: crate::FileAstId,
    /// `true` for an `expect` declaration, `false` for an `actual`.
    pub is_expect: bool,
    /// The KMP source set this declaration's file belongs to, read off its
    /// logical path by directory convention. `None` when the path follows no
    /// `src/<sourceSet>/…` layout (a flat, non-KMP project).
    pub source_set: Option<SourceSet>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Signature {
    params: Vec<TypeRef>,
    context: Vec<TypeRef>,
    receiver: Option<TypeRef>,
    result: Option<TypeRef>,
    arity: usize,
    suspend: bool,
    mutable: bool,
}

impl Signature {
    // Expand explicit imports before comparing the spelling of a type. Type-use
    // annotations have no bearing on the identity of an overload.
    fn normalize(
        &mut self,
        imports: &[ImportItem],
        package: &str,
        platform: vlie_common::TargetPlatform,
    ) {
        let mut pending: Vec<_> = self
            .params
            .iter_mut()
            .chain(&mut self.context)
            .chain(&mut self.receiver)
            .chain(&mut self.result)
            .collect();
        while let Some(ty) = pending.pop() {
            match ty {
                TypeRef::Annotated { inner, .. } => {
                    *ty = std::mem::replace(inner.as_mut(), TypeRef::Error);
                    pending.push(ty);
                }
                TypeRef::Named {
                    name,
                    qualifier,
                    type_args,
                    qualifier_args,
                    ..
                } => {
                    pending.extend(type_args.iter_mut());
                    pending.extend(qualifier_args.iter_mut().flatten());
                    if qualifier.is_empty()
                        && let Some(path) = imports.iter().find_map(|i| match i {
                            ImportItem::Named { path, alias, .. }
                                if alias.as_ref().or(path.last()) == Some(name) =>
                            {
                                Some(path)
                            }
                            _ => None,
                        })
                        && let Some((simple, prefix)) = path.split_last()
                    {
                        *name = simple.clone();
                        *qualifier = prefix.into();
                    }
                    if !qualifier.is_empty() {
                        let prefix = qualifier
                            .iter()
                            .map(Name::as_str)
                            .collect::<Vec<_>>()
                            .join(".");
                        if prefix == package || platform.kotlin_imports().contains(&prefix.as_str())
                        {
                            *qualifier = Box::default();
                        }
                    }
                }
                TypeRef::Array { element } | TypeRef::DefinitelyNonNull(element) => {
                    pending.push(element);
                }
                TypeRef::Function {
                    context,
                    receiver,
                    params,
                    ret,
                    ..
                } => {
                    pending.extend(context.iter_mut());
                    pending.extend(receiver.as_deref_mut());
                    pending.extend(params.iter_mut());
                    pending.push(ret);
                }
                TypeRef::Wildcard {
                    bound: Some((_, inner)),
                } => pending.push(inner),
                TypeRef::Intersection(parts) => pending.extend(parts.iter_mut()),
                _ => {}
            }
        }
    }
}

impl ExpectActualDecl {
    /// Whether this actual matches the expected declaration in the refinement graph.
    pub fn fulfills(&self, expected: &Self) -> bool {
        if self.is_expect
            || !expected.is_expect
            || self.match_key() != expected.match_key()
            || self.owners != expected.owners
        {
            return false;
        }
        if let (Some(_), Some(parent)) = (&self.compilation, &expected.compilation)
            && !self.ancestors.contains(parent)
        {
            return false;
        }
        let a = &self.signature;
        let b = &expected.signature;
        a.params == b.params
            && a.context == b.context
            && a.receiver == b.receiver
            && a.arity == b.arity
            && a.suspend == b.suspend
            && (!b.mutable || a.mutable)
            && (a.result.is_none() || b.result.is_none() || a.result == b.result)
    }

    /// The match key: two declarations pair only when their `(package, name,
    /// kind)` agree.
    pub fn match_key(&self) -> (&str, &str, ExpectActualKind) {
        (self.package.as_str(), self.name.as_str(), self.kind)
    }

    /// Whether this declaration sits in a source set of the wrong kind for its
    /// role: an `expect` belongs in a *common* source set and an `actual` in a
    /// *platform* one. `false` when the source set is unknown (no KMP layout) —
    /// the misplacement fact is only sound where the layout is present.
    pub fn is_misplaced(&self) -> bool {
        if self.compilation.is_some() {
            return !self.is_expect && self.ancestors.is_empty();
        }
        match &self.source_set {
            Some(s) if self.is_expect => s.kind == SourceSetKind::Platform,
            Some(s) => s.kind == SourceSetKind::Common,
            None => false,
        }
    }
}

/// Index declarations once per owning source file, including class members.
#[salsa::tracked(returns(clone))]
pub fn workspace_expect_actual_index(db: &dyn Db) -> Arc<[ExpectActualDecl]> {
    let Some(workspace) = db.workspace() else {
        return Arc::default();
    };
    let files = workspace.files(db).clone();
    let mut out: Vec<ExpectActualDecl> = Vec::new();

    let mut paths = FxHashSet::default();
    let mut owners = rustc_hash::FxHashMap::default();
    if let Some(table) = db.file_compilations() {
        for file in files.iter() {
            if let Some(source) = db.lookup_file(*file)
                && let Some(id) = table.by_file(db).get(file)
            {
                owners
                    .entry(source.path(db).clone())
                    .or_insert_with(FxHashSet::default)
                    .insert(id.clone());
            }
        }
    }
    let mut ancestry = rustc_hash::FxHashMap::default();
    for &file_id in files.iter() {
        let Some(source_file) = db.lookup_file(file_id) else {
            continue;
        };
        let source_set = classify_source_set(source_file.path(db));
        let compilation = db
            .file_compilations()
            .and_then(|table| table.compilation_of(db, file_id));
        let ancestors: Arc<[CompilationId]> =
            if let (Some(table), Some(id)) = (db.file_compilations(), &compilation) {
                let graph = table.compilations(db);
                let ancestors = ancestry.entry(id.clone()).or_insert_with(|| {
                    let mut ancestors = Vec::new();
                    let mut pending = vec![id];
                    let mut seen = FxHashSet::default();
                    while let Some(next) = pending.pop() {
                        if seen.insert(next)
                            && let Some(set) = graph.get(next)
                        {
                            if next != id {
                                ancestors.push(next.clone());
                            }
                            pending.extend(&set.kmp_depends_on);
                        }
                    }
                    Arc::<[CompilationId]>::from(ancestors)
                });
                // A shared physical file declares its symbols in the least
                // refined view, regardless of workspace enumeration order.
                let path = source_file.path(db);
                if owners
                    .get(path)
                    .is_some_and(|views| ancestors.iter().any(|a| views.contains(a)))
                    || !paths.insert((id.module.clone(), path.clone()))
                {
                    continue;
                }
                Arc::clone(ancestors)
            } else {
                Arc::default()
            };
        let tree = item_tree(db, source_file);
        let package: SmolStr = tree
            .package
            .as_ref()
            .map(|p| {
                p.segments()
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(".")
                    .into()
            })
            .unwrap_or_default();

        let mut pending: Vec<_> = tree
            .items
            .iter()
            .rev()
            .map(|item| (item.clone(), Vec::new(), false))
            .collect();
        while let Some((item, owners, inherited_expect)) = pending.pop() {
            let Some((name, modifiers, kind, ast_id)) = expect_actual_shape(&item) else {
                continue;
            };
            let is_expect = inherited_expect || modifiers.contains(Modifiers::EXPECT);
            let is_actual = modifiers.contains(Modifiers::ACTUAL);
            let mut signature = match &item {
                Item::Class(c) => {
                    let mut path = owners.clone();
                    path.push(SmolStr::new(name));
                    for member in c.members.iter().rev() {
                        if member.is_generated() {
                            continue;
                        }
                        let nested = match member {
                            MemberItem::Nested(n) => Item::Class(Arc::clone(n)),
                            MemberItem::Method(f) => Item::Function(f.clone()),
                            MemberItem::Property(p) => Item::Property(p.clone()),
                            MemberItem::TypeAlias(a) => Item::TypeAlias(a.clone()),
                            _ => continue,
                        };
                        pending.push((nested, path.clone(), is_expect));
                    }
                    Signature {
                        arity: c.type_params.len(),
                        ..Signature::default()
                    }
                }
                Item::TypeAlias(a) => Signature {
                    arity: a.type_params.len(),
                    ..Signature::default()
                },
                Item::Function(f) => Signature {
                    params: f.params.iter().map(|p| p.type_ref.clone()).collect(),
                    context: f
                        .context_params
                        .iter()
                        .map(|p| p.type_ref.clone())
                        .collect(),
                    receiver: f.receiver_type.clone(),
                    result: f.return_type.clone(),
                    arity: f.type_params.len(),
                    suspend: f.modifiers.contains(Modifiers::SUSPEND),
                    mutable: false,
                },
                Item::Property(p) => Signature {
                    context: p
                        .context_params
                        .iter()
                        .map(|p| p.type_ref.clone())
                        .collect(),
                    mutable: p.is_var,
                    receiver: p.receiver_type.clone(),
                    result: p.type_ref.clone(),
                    arity: p.type_params.len(),
                    ..Signature::default()
                },
                _ => continue,
            };
            if !is_expect && !is_actual {
                continue;
            }
            signature.normalize(
                &tree.imports,
                &package,
                vlie_salsa::target_platform_of(db, file_id),
            );
            out.push(ExpectActualDecl {
                is_alias: matches!(item, Item::TypeAlias(_)),
                package: package.clone(),
                name: SmolStr::new(name),
                kind,
                compilation: compilation.clone(),
                ancestors: Arc::clone(&ancestors),
                owners,
                signature,
                file: file_id,
                ast_id,
                is_expect,
                source_set: source_set.clone(),
            });
        }
    }

    Arc::from(out)
}

/// The result of matching the workspace's declarations by signature and ancestry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExpectActualAnalysis {
    /// `actual` declarations whose match key has no corresponding `expect`
    /// anywhere in the workspace (`ACTUAL_WITHOUT_EXPECT`). Sound in a complete
    /// workspace: an `actual` is only legal opposite an `expect`.
    pub orphan_actuals: Vec<ExpectActualDecl>,
    /// `expect` declarations with no matching `actual`. Advisory until the
    /// source-set graph exists, since a real project supplies the `actual` in a
    /// platform source set that may not be loaded.
    pub unmatched_expects: Vec<ExpectActualDecl>,
}

/// Match the workspace `expect`/`actual` index by key, classifying orphan
/// `actual`s and unmatched `expect`s. Pure over the index — the matching layer
/// the `ExpectActualIncompatible` diagnostic consumes.
pub fn analyze_expect_actual(index: &[ExpectActualDecl]) -> ExpectActualAnalysis {
    let mut groups = rustc_hash::FxHashMap::default();
    for d in index {
        groups.entry(d.match_key()).or_insert_with(Vec::new).push(d);
    }
    // An actual typealias supplies the entire expected class through its target.
    // Only aliases paired with the right class in a refining view qualify.
    let mut aliased = FxHashSet::default();
    for alias in index.iter().filter(|d| d.is_alias && !d.is_expect) {
        for expected in groups[&alias.match_key()]
            .iter()
            .filter(|d| alias.fulfills(d))
        {
            let mut path = expected.owners.clone();
            path.push(expected.name.clone());
            aliased.insert((expected.file, path));
        }
    }
    ExpectActualAnalysis {
        orphan_actuals: index
            .iter()
            .filter(|d| !d.is_expect && !groups[&d.match_key()].iter().any(|e| d.fulfills(e)))
            .cloned()
            .collect(),
        unmatched_expects: index
            .iter()
            .filter(|d| d.is_expect && !groups[&d.match_key()].iter().any(|a| a.fulfills(d)))
            .filter(|d| {
                !(1..=d.owners.len()).any(|n| aliased.contains(&(d.file, d.owners[..n].to_vec())))
            })
            .cloned()
            .collect(),
    }
}

/// The `(name, modifiers, kind, ast_id)` of a top-level item that can be
/// `expect`/`actual` — a named class, function, or property. `None` for
/// anything else.
fn expect_actual_shape(
    item: &Item,
) -> Option<(&str, Modifiers, ExpectActualKind, crate::FileAstId)> {
    match item {
        Item::TypeAlias(a) => Some((
            a.name.as_str(),
            a.modifiers,
            ExpectActualKind::Class,
            a.ast_id,
        )),
        Item::Class(c) => c
            .name
            .as_ref()
            .map(|n| (n.as_str(), c.modifiers, ExpectActualKind::Class, c.ast_id)),
        Item::Function(f) => Some((
            f.name.as_str(),
            f.modifiers,
            ExpectActualKind::Function,
            f.ast_id,
        )),
        Item::Property(p) => Some((
            p.name.as_str(),
            p.modifiers,
            ExpectActualKind::Property,
            p.ast_id,
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    #[test]
    fn intermediate_sets_refine_only_their_own_ancestors() {
        use std::collections::BTreeMap;

        let mut db = TestDb::new();
        let (_, common) = db.add_kotlin("package p\nexpect class C { fun f(i: Int) }");
        let (_, apple) = db.add_kotlin("package p\nactual class C { actual fun f(i: Int) {} }");
        let (_, other) = db.add_kotlin("package p\nactual class C");
        db.seal_workspace();
        let id = |name: &str| CompilationId {
            module: "app".into(),
            name: name.into(),
        };
        let set = |parents: &[&str]| vlie_salsa::Compilation {
            kmp_depends_on: parents.iter().map(|name| id(name)).collect(),
            ..Default::default()
        };
        let table = vlie_salsa::FileCompilations::builder(
            BTreeMap::from([
                (common, id("common")),
                (apple, id("apple")),
                (other, id("other")),
            ]),
            BTreeMap::from([
                (id("common"), set(&[])),
                (id("native"), set(&["common"])),
                (id("apple"), set(&["native"])),
                (id("other"), set(&[])),
            ]),
        )
        .new(db.db());
        db.db_mut().set_file_compilations(table);
        let index = workspace_expect_actual_index(db.db());
        assert_eq!(index.len(), 5);
        let analysis = analyze_expect_actual(&index);
        assert!(analysis.unmatched_expects.is_empty());
        assert_eq!(analysis.orphan_actuals.len(), 1);
        assert_eq!(analysis.orphan_actuals[0].file, other);
    }

    #[test]
    fn nested_and_aliased_members_and_enum_synthetics() {
        let mut db = TestDb::new();
        db.add_kotlin("package p\nexpect class C { class N { fun f(i: Int) } }\nexpect enum class E { A }\nexpect class Alias { fun size(): Int }");
        db.add_kotlin("package p\nimport kotlin.Int as NumberAlias\nactual class C { actual class N { actual fun f(i: NumberAlias) {} } }\nactual enum class E { A }\nactual typealias Alias = Impl\nclass Impl { fun size() = 0 }");
        db.seal_workspace();
        let index = workspace_expect_actual_index(db.db());
        assert!(
            index
                .iter()
                .any(|d| d.name == "f" && d.owners == ["C", "N"])
        );
        assert!(!index.iter().any(|d| d.name == "values"));
        let result = analyze_expect_actual(&index);
        assert!(result.orphan_actuals.is_empty(), "{result:?}");
        assert!(result.unmatched_expects.is_empty(), "{result:?}");
    }

    #[test]
    fn actual_alias_and_overloads_are_paired_by_signature() {
        let mut db = TestDb::new();
        db.add_kotlin("package p\nexpect class C\nexpect fun f(a: Int)\nexpect fun f(a: String)");
        db.add_kotlin("package p\nactual typealias C = String\nactual fun f(a: String)");
        db.seal_workspace();
        let index = workspace_expect_actual_index(db.db());
        let analysis = analyze_expect_actual(&index);
        assert!(analysis.orphan_actuals.is_empty());
        assert_eq!(analysis.unmatched_expects.len(), 1);
        assert_eq!(analysis.unmatched_expects[0].name, "f");
    }

    #[test]
    fn index_collects_expect_and_actual_across_files() {
        let mut db = TestDb::new();
        db.add_kotlin("package p\nexpect class C\nexpect fun f()");
        db.add_kotlin("package p\nactual class C\nactual fun f()");
        db.seal_workspace();
        let index = workspace_expect_actual_index(db.db());
        assert_eq!(index.len(), 4, "two expects + two actuals: {index:?}");
        assert_eq!(index.iter().filter(|d| d.is_expect).count(), 2);
        assert_eq!(index.iter().filter(|d| !d.is_expect).count(), 2);

        // `expect class C` and `actual class C` share a match key.
        let expect_c = index.iter().find(|d| d.is_expect && d.name == "C").unwrap();
        let actual_c = index
            .iter()
            .find(|d| !d.is_expect && d.name == "C")
            .unwrap();
        assert_eq!(expect_c.match_key(), actual_c.match_key());
        assert_eq!(expect_c.kind, ExpectActualKind::Class);
    }

    #[test]
    fn orphan_actual_has_no_matching_expect() {
        let mut db = TestDb::new();
        db.add_kotlin("package p\nactual class Orphan");
        db.seal_workspace();
        let index = workspace_expect_actual_index(db.db());
        let orphan = index.iter().find(|d| d.name == "Orphan").unwrap();
        assert!(!orphan.is_expect);
        let has_expect = index
            .iter()
            .any(|d| d.is_expect && d.match_key() == orphan.match_key());
        assert!(!has_expect, "orphan actual has no matching expect");
    }

    #[test]
    fn analysis_pairs_matching_and_flags_orphans() {
        let mut db = TestDb::new();
        db.add_kotlin("package p\nexpect class C\nexpect fun missingActual()");
        db.add_kotlin("package p\nactual class C\nactual fun orphan()");
        db.seal_workspace();
        let index = workspace_expect_actual_index(db.db());
        let analysis = analyze_expect_actual(&index);

        // `actual fun orphan()` has no matching expect.
        let orphans: Vec<&str> = analysis
            .orphan_actuals
            .iter()
            .map(|d| d.name.as_str())
            .collect();
        assert_eq!(orphans, ["orphan"]);

        // `expect fun missingActual()` has no matching actual.
        let unmatched: Vec<&str> = analysis
            .unmatched_expects
            .iter()
            .map(|d| d.name.as_str())
            .collect();
        assert_eq!(unmatched, ["missingActual"]);

        // `class C` is matched on both sides — in neither list.
        assert!(!orphans.contains(&"C"));
        assert!(!unmatched.contains(&"C"));
    }

    #[test]
    fn analysis_kind_mismatch_is_not_a_match() {
        // `expect class C` vs `actual fun C` — different kinds, so neither pairs.
        let mut db = TestDb::new();
        db.add_kotlin("package p\nexpect class C");
        db.add_kotlin("package p\nactual fun C()");
        db.seal_workspace();
        let index = workspace_expect_actual_index(db.db());
        let analysis = analyze_expect_actual(&index);
        assert_eq!(analysis.orphan_actuals.len(), 1, "actual fun C is orphan");
        assert_eq!(
            analysis.unmatched_expects.len(),
            1,
            "expect class C unmatched"
        );
    }

    #[test]
    fn source_set_is_read_from_the_kmp_path() {
        use vlie_common::Language;
        use vlie_common::kmp::SourceSetKind;
        let mut db = TestDb::new();
        db.add_file_at(
            "p/src/commonMain/kotlin/C.kt",
            "package p\nexpect class C",
            Language::Kotlin,
        );
        db.add_file_at(
            "p/src/jvmMain/kotlin/C.kt",
            "package p\nactual class C",
            Language::Kotlin,
        );
        db.seal_workspace();
        let index = workspace_expect_actual_index(db.db());

        let expect_c = index.iter().find(|d| d.is_expect).unwrap();
        assert_eq!(expect_c.source_set.as_ref().unwrap().name, "commonMain");
        assert_eq!(
            expect_c.source_set.as_ref().unwrap().kind,
            SourceSetKind::Common
        );
        assert!(
            !expect_c.is_misplaced(),
            "expect in commonMain is well-placed"
        );

        let actual_c = index.iter().find(|d| !d.is_expect).unwrap();
        assert_eq!(
            actual_c.source_set.as_ref().unwrap().kind,
            SourceSetKind::Platform
        );
        assert!(!actual_c.is_misplaced(), "actual in jvmMain is well-placed");
    }

    #[test]
    fn misplaced_expect_and_actual_are_flagged() {
        use vlie_common::Language;
        let mut db = TestDb::new();
        // expect in a platform set, actual in common — both misplaced.
        db.add_file_at(
            "p/src/jvmMain/kotlin/C.kt",
            "package p\nexpect class C",
            Language::Kotlin,
        );
        db.add_file_at(
            "p/src/commonMain/kotlin/C.kt",
            "package p\nactual class C",
            Language::Kotlin,
        );
        db.seal_workspace();
        let index = workspace_expect_actual_index(db.db());
        assert!(
            index.iter().all(|d| d.is_misplaced()),
            "both are misplaced: {index:?}"
        );
    }

    #[test]
    fn flat_project_has_no_source_set_and_no_misplacement() {
        // The default `add_kotlin` path is not a KMP layout the classifier can
        // resolve a common/platform distinction from at declaration granularity.
        let mut db = TestDb::new();
        db.add_kotlin("package p\nexpect class C");
        db.seal_workspace();
        let index = workspace_expect_actual_index(db.db());
        let d = index.iter().find(|d| d.name == "C").unwrap();
        // No source set is misplaced-flagged: the fact is unsound without layout.
        assert!(!d.is_misplaced());
    }

    #[test]
    fn plain_declarations_are_not_indexed() {
        let mut db = TestDb::new();
        db.add_kotlin("package p\nclass Plain\nfun g()");
        db.seal_workspace();
        let index = workspace_expect_actual_index(db.db());
        assert!(index.is_empty(), "plain declarations excluded: {index:?}");
    }
}
