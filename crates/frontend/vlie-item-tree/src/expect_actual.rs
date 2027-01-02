// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Multiplatform declaration matching across the directed source-set graph.
//! Without a build graph, matching still checks declaration signatures.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_core::FileId;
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
        platform: vlie_core::TargetPlatform,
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

/// Which parameters of an `actual` declaration of `file` its `expect` one
/// gives a default: those of the function `decl`, or of the primary
/// constructor of the class `decl`. `None` when no `expect` declaration it
/// fulfills stands in a source set it refines.
pub fn expected_defaults(db: &dyn Db, file: FileId, decl: crate::FileAstId) -> Option<Vec<bool>> {
    let index = workspace_expect_actual_index(db);
    let file = vlie_salsa::declaring_file(db, file);
    let actual = index
        .iter()
        .find(|d| !d.is_expect && d.file == file && d.ast_id == decl)?;
    let expect = index.iter().find(|d| actual.fulfills(d))?;
    let tree = item_tree(db, db.lookup_file(expect.file)?);
    let mut pending: Vec<PendingItem<'_>> = tree
        .items
        .iter()
        .filter_map(PendingItem::from_item)
        .collect();
    while let Some(item) = pending.pop() {
        let params = match item {
            PendingItem::Function(f) if f.ast_id == expect.ast_id => &f.params,
            PendingItem::Class(class) if class.ast_id == expect.ast_id => {
                class.members.iter().find_map(|m| match m {
                    MemberItem::Constructor(c) if c.modifiers.contains(Modifiers::PRIMARY) => {
                        Some(&c.params)
                    }
                    _ => None,
                })?
            }
            PendingItem::Class(class) => {
                pending.extend(class.members.iter().filter_map(PendingItem::from_member));
                continue;
            }
            _ => continue,
        };
        return Some(params.iter().map(|p| p.has_default()).collect());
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
            platform: vlie_core::TargetPlatform,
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
