// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Multiplatform declaration matching across the directed source-set graph.
//! Without a build graph, matching still checks declaration signatures.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_common::FileId;
use vlie_salsa::{CompilationId, Db};

use crate::item_tree::{
    ClassItem, FunctionItem, ImportItem, Item, MemberItem, Modifiers, Name, PropertyItem,
    TypeAliasItem, TypeRef,
};
use crate::queries::item_tree;

/// The declaration kind of an `expect`/`actual` entry — a match requires the
/// kinds to agree (an `expect fun` is not satisfied by an `actual class`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ExpectActualKind {
    /// A class, interface, object, enum, or `actual typealias`.
    Class,
    /// A function or method.
    Function,
    /// A property.
    Property,
}

/// One `expect` or `actual` declaration found in the workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpectActualDecl {
    /// Compilation that owns the declaration.
    pub compilation: Option<CompilationId>,
    /// All source sets this declaration refines.
    pub ancestors: Arc<[CompilationId]>,
    /// Enclosing classes, from outermost to innermost.
    pub owners: Vec<SmolStr>,
    signature: Signature,
    /// Dotted package (empty for the default package).
    pub package: SmolStr,
    /// Simple declaration name.
    pub name: SmolStr,
    /// Whether this entry is a class, function, or property.
    pub kind: ExpectActualKind,
    /// Declaring file containing this declaration.
    pub file: FileId,
    /// The declaration node's id in `file`.
    pub ast_id: crate::FileAstId,
    /// `true` for an `expect` declaration, `false` for an `actual`.
    pub is_expect: bool,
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
                TypeRef::Array { element, .. } | TypeRef::DefinitelyNonNull(element) => {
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
}

/// Which primary constructor parameters of the `actual` class `class` of
/// `file` its `expect` class gives a default: `None` when no `expect` class of
/// its name stands in a source set it refines.
pub(crate) fn expected_constructor_defaults(
    db: &dyn Db,
    file: FileId,
    class: crate::FileAstId,
) -> Option<Vec<bool>> {
    let index = workspace_expect_actual_index(db);
    let file = vlie_salsa::declaring_file(db, file);
    let actual = index
        .iter()
        .find(|d| !d.is_expect && d.file == file && d.ast_id == class)?;
    let expect = index.iter().find(|d| actual.fulfills(d))?;
    let tree = item_tree(db, db.lookup_file(expect.file)?);
    let mut pending: Vec<&ClassItem> = tree
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Class(class) => Some(class.as_ref()),
            _ => None,
        })
        .collect();
    while let Some(class) = pending.pop() {
        if class.ast_id != expect.ast_id {
            pending.extend(class.members.iter().filter_map(|m| match m {
                MemberItem::Nested(nested) => Some(nested.as_ref()),
                _ => None,
            }));
            continue;
        }
        return class.members.iter().find_map(|m| match m {
            MemberItem::Constructor(c) if c.modifiers.contains(Modifiers::PRIMARY) => {
                Some(c.params.iter().map(|p| p.has_default()).collect())
            }
            _ => None,
        });
    }
    None
}

/// Borrowed worklist item for walking declarations without cloning AST items.
enum PendingItem<'a> {
    Class(&'a ClassItem),
    Function(&'a FunctionItem),
    Property(&'a PropertyItem),
    TypeAlias(&'a TypeAliasItem),
}

impl<'a> PendingItem<'a> {
    fn from_item(item: &'a Item) -> Option<Self> {
        match item {
            Item::Class(c) => Some(Self::Class(c)),
            Item::Function(f) => Some(Self::Function(f)),
            Item::Property(p) => Some(Self::Property(p)),
            Item::TypeAlias(a) => Some(Self::TypeAlias(a)),
            Item::Module(_) => None,
        }
    }

    fn from_member(member: &'a MemberItem) -> Option<Self> {
        match member {
            MemberItem::Nested(n) => Some(Self::Class(n)),
            MemberItem::Method(f) => Some(Self::Function(f)),
            MemberItem::Property(p) => Some(Self::Property(p)),
            MemberItem::TypeAlias(a) => Some(Self::TypeAlias(a)),
            _ => None,
        }
    }

    fn shape(&self) -> Option<(&'a str, Modifiers, ExpectActualKind, crate::FileAstId)> {
        match self {
            Self::TypeAlias(a) => Some((
                a.name.as_str(),
                a.modifiers,
                ExpectActualKind::Class,
                a.ast_id,
            )),
            Self::Class(c) => c
                .name
                .as_ref()
                .map(|n| (n.as_str(), c.modifiers, ExpectActualKind::Class, c.ast_id)),
            Self::Function(f) => Some((
                f.name.as_str(),
                f.modifiers,
                ExpectActualKind::Function,
                f.ast_id,
            )),
            Self::Property(p) => Some((
                p.name.as_str(),
                p.modifiers,
                ExpectActualKind::Property,
                p.ast_id,
            )),
        }
    }
}

/// Index declarations once per declaring file
/// ([`vlie_salsa::declaring_file`]), including class members.
#[salsa::tracked(returns(clone))]
pub fn workspace_expect_actual_index(db: &dyn Db) -> Arc<[ExpectActualDecl]> {
    let Some(workspace) = db.workspace() else {
        return Arc::default();
    };
    let files = workspace.files(db).clone();
    let compilations = db.file_compilations();
    let refinement = compilations.map(|table| table.refinement(db));
    let mut out: Vec<ExpectActualDecl> = Vec::new();

    for &file_id in files.iter() {
        // A shared file declares its symbols in the least refined source
        // set, whatever order the workspace lists its views in.
        if vlie_salsa::declaring_file(db, file_id) != file_id {
            continue;
        }
        let Some(source_file) = db.lookup_file(file_id) else {
            continue;
        };
        if !source_file.language(db).is_kotlin() {
            continue;
        }
        let tree = item_tree(db, source_file);
        let mut pending: Vec<(PendingItem<'_>, Vec<SmolStr>, bool)> = tree
            .items
            .iter()
            .rev()
            .filter_map(PendingItem::from_item)
            .map(|item| (item, Vec::new(), false))
            .collect();
        struct FileMeta {
            package: SmolStr,
            compilation: Option<CompilationId>,
            ancestors: Arc<[CompilationId]>,
            platform: vlie_common::TargetPlatform,
        }
        let mut file_meta: Option<FileMeta> = None;

        while let Some((item, owners, inherited_expect)) = pending.pop() {
            let Some((name, modifiers, kind, ast_id)) = item.shape() else {
                continue;
            };
            let is_expect = inherited_expect || modifiers.contains(Modifiers::EXPECT);
            let is_actual = modifiers.contains(Modifiers::ACTUAL);
            if !is_expect && !is_actual {
                continue;
            }
            let mut signature = match item {
                PendingItem::Class(c) => {
                    let mut path = owners.clone();
                    path.push(SmolStr::new(name));
                    for member in c.members.iter().rev() {
                        if member.is_generated() {
                            continue;
                        }
                        if let Some(nested) = PendingItem::from_member(member) {
                            pending.push((nested, path.clone(), is_expect));
                        }
                    }
                    Signature {
                        arity: c.type_params.len(),
                        ..Signature::default()
                    }
                }
                PendingItem::TypeAlias(a) => Signature {
                    arity: a.type_params.len(),
                    ..Signature::default()
                },
                PendingItem::Function(f) => Signature {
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
                PendingItem::Property(p) => Signature {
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
            };
            let meta = file_meta.get_or_insert_with(|| {
                let package: SmolStr = tree
                    .package
                    .as_ref()
                    .map(|p| {
                        p.segments()
                            .iter()
                            .map(Name::as_str)
                            .collect::<Vec<_>>()
                            .join(".")
                            .into()
                    })
                    .unwrap_or_default();
                let compilation = compilations.and_then(|table| table.compilation_of(db, file_id));
                let ancestors = match (refinement, &compilation) {
                    (Some(graph), Some(id)) => graph.ancestors(id),
                    _ => Arc::default(),
                };
                let platform = vlie_salsa::target_platform_of(db, file_id);
                FileMeta {
                    package,
                    compilation,
                    ancestors,
                    platform,
                }
            });
            signature.normalize(&tree.imports, &meta.package, meta.platform);
            out.push(ExpectActualDecl {
                package: meta.package.clone(),
                name: SmolStr::new(name),
                kind,
                compilation: meta.compilation.clone(),
                ancestors: Arc::clone(&meta.ancestors),
                owners,
                signature,
                file: file_id,
                ast_id,
                is_expect,
            });
        }
    }

    Arc::from(out)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use vlie_salsa::TestDb;

    use super::*;

    #[test]
    fn intermediate_sets_refine_only_their_own_ancestors() {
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
        let expect_c = index.iter().find(|d| d.is_expect && d.name == "C").unwrap();
        let apple_c = index
            .iter()
            .find(|d| !d.is_expect && d.file == apple && d.name == "C")
            .unwrap();
        let other_c = index
            .iter()
            .find(|d| !d.is_expect && d.file == other && d.name == "C")
            .unwrap();
        assert!(apple_c.fulfills(expect_c));
        assert!(!other_c.fulfills(expect_c));
    }

    #[test]
    fn nested_and_aliased_members_and_enum_synthetics() {
        let mut db = TestDb::new();
        db.add_kotlin(
            "package p\nexpect class C { class N { fun f(i: Int) } }\n\
             expect enum class E { A }\nexpect class Alias { fun size(): Int }",
        );
        db.add_kotlin(
            "package p\nimport kotlin.Int as NumberAlias\n\
             actual class C { actual class N { actual fun f(i: NumberAlias) {} } }\n\
             actual enum class E { A }\nactual typealias Alias = Impl\n\
             class Impl { fun size() = 0 }",
        );
        db.seal_workspace();
        let index = workspace_expect_actual_index(db.db());
        let expect_f = index
            .iter()
            .find(|d| d.is_expect && d.name == "f" && d.owners == ["C", "N"])
            .unwrap();
        let actual_f = index
            .iter()
            .find(|d| !d.is_expect && d.name == "f" && d.owners == ["C", "N"])
            .unwrap();
        assert!(actual_f.fulfills(expect_f));
        assert!(!index.iter().any(|d| d.name == "values"));
        let expect_alias = index
            .iter()
            .find(|d| d.is_expect && d.name == "Alias")
            .unwrap();
        let actual_alias = index
            .iter()
            .find(|d| !d.is_expect && d.name == "Alias")
            .unwrap();
        assert!(actual_alias.fulfills(expect_alias));
    }

    #[test]
    fn actual_alias_and_overloads_are_paired_by_signature() {
        let mut db = TestDb::new();
        db.add_kotlin("package p\nexpect class C\nexpect fun f(a: Int)\nexpect fun f(a: String)");
        db.add_kotlin("package p\nactual typealias C = String\nactual fun f(a: String)");
        db.seal_workspace();
        let index = workspace_expect_actual_index(db.db());
        let actual_f = index
            .iter()
            .find(|d| !d.is_expect && d.name == "f")
            .unwrap();
        let matched: Vec<_> = index
            .iter()
            .filter(|d| d.is_expect && actual_f.fulfills(d))
            .collect();
        assert_eq!(matched.len(), 1);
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

        let expect_c = index.iter().find(|d| d.is_expect && d.name == "C").unwrap();
        let actual_c = index
            .iter()
            .find(|d| !d.is_expect && d.name == "C")
            .unwrap();
        assert_eq!(expect_c.match_key(), actual_c.match_key());
        assert_eq!(expect_c.kind, ExpectActualKind::Class);
        assert!(actual_c.fulfills(expect_c));
    }

    #[test]
    fn orphan_actual_and_kind_mismatch_do_not_fulfill() {
        let mut db = TestDb::new();
        db.add_kotlin("package p\nexpect class C");
        db.add_kotlin("package p\nactual fun C()\nactual class Orphan");
        db.seal_workspace();
        let index = workspace_expect_actual_index(db.db());
        let expect_c = index.iter().find(|d| d.is_expect && d.name == "C").unwrap();
        let actual_fn = index
            .iter()
            .find(|d| !d.is_expect && d.name == "C")
            .unwrap();
        let orphan = index.iter().find(|d| d.name == "Orphan").unwrap();
        assert!(!actual_fn.fulfills(expect_c));
        assert!(!orphan.fulfills(expect_c));
    }

    #[test]
    fn plain_declarations_and_java_files_are_skipped() {
        let mut db = TestDb::new();
        db.add_java("package p;\npublic class JavaClass { void m() {} }");
        db.add_kotlin("package p\nclass Plain { fun m() {} }\nfun g()");
        db.seal_workspace();
        let index = workspace_expect_actual_index(db.db());
        assert!(
            index.is_empty(),
            "plain/Java declarations excluded: {index:?}"
        );
    }

    #[test]
    fn expected_constructor_defaults_follow_refining_expect_class() {
        let mut db = TestDb::new();
        let (_, common) =
            db.add_kotlin("package p\nexpect class Config(a: Int, b: String = \"x\", c: Int = 1)");
        let (jvm_file, jvm) = db.add_kotlin(
            "package p\nactual class Config actual constructor(a: Int, b: String, c: Int)",
        );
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
            BTreeMap::from([(common, id("common")), (jvm, id("jvm"))]),
            BTreeMap::from([(id("common"), set(&[])), (id("jvm"), set(&["common"]))]),
        )
        .new(db.db());
        db.db_mut().set_file_compilations(table);
        let Item::Class(actual_class) = &item_tree(db.db(), jvm_file).items[0] else {
            panic!("expected class");
        };
        assert_eq!(
            expected_constructor_defaults(db.db(), jvm, actual_class.ast_id),
            Some(vec![false, true, true])
        );
    }
}
