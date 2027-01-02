// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Receiver-sensitive indexing of Kotlin source extensions (SPC-0270).

use rustc_hash::FxHashMap;
use smol_str::{SmolStr, format_smolstr};
use vlie_declaration_visibility::compilation_sees;
use vlie_item_tree::expect_actual::{ExpectActualKind, workspace_expect_actual_index};
use vlie_item_tree::item_tree::{FileAstId, Item, TypeParam, TypeRef, Visibility};
use vlie_item_tree::module_units::{SymbolUnit, symbol_units};
use vlie_item_tree::queries::item_tree;
use vlie_library_index::ANY_RECEIVER;
use vlie_salsa::{Db, FileId, Name, SourceFile, TypeId};
use vlie_workspace_type_index::source_members_in_unit;

use crate::declaration_resolver::class_named;

pub use vlie_workspace_type_index::{
    SourceCallable, SourceTopLevel, SourceTypeAlias, source_callables_in, source_callables_named,
    source_callables_without_receiver, source_package_aliases,
};

/// The top-level extensions Kotlin source declares on the class whose
/// [`receiver_key`](vlie_metadata_kotlin::receiver_key) is `receiver`, each with its
/// name, module by module: those named `name`, or all of them without one.
/// It asks nothing about who sees them.
pub fn source_extensions_on<'db>(
    db: &'db dyn Db,
    receiver: &str,
    name: Option<&str>,
) -> Vec<(&'db str, SourceTopLevel<'db>)> {
    let receiver = Name::new(db, SmolStr::new(receiver));
    let mut found = Vec::new();
    for &unit in symbol_units(db).iter() {
        let members = source_members_in_unit(db, unit);
        let Some(positions) = unit_extensions(db, unit).by_receiver.get(&receiver) else {
            continue;
        };
        let at = |&position: &u32| members.get(position as usize);
        // The members are sorted by name, so the positions are too.
        let positions = match name {
            Some(name) => {
                let named = |p: &u32| at(p).map(|(declared, _)| &**declared);
                let start = positions.partition_point(|p| named(p) < Some(name));
                let rest = &positions[start..];
                &rest[..rest.partition_point(|p| named(p) == Some(name))]
            }
            None => positions,
        };
        found.extend(
            positions
                .iter()
                .filter_map(at)
                .map(|(name, member)| (&**name, *member)),
        );
    }
    found
}

/// The extensions of one module by erased receiver class.
#[derive(Debug, PartialEq, Eq, salsa::SalsaValue)]
struct ModuleExtensions<'db> {
    /// The positions of each receiver's extensions in the module's
    /// [`source_members_in_unit`] table, in that order.
    by_receiver: FxHashMap<Name<'db>, Vec<u32>>,
}

/// The extensions of `unit` by receiver. A receiver's class can come from
/// any file, so an edit that changes how a type name resolves recomputes the
/// table, and one that leaves every receiver alone backdates it.
#[salsa::tracked(returns(ref))]
fn unit_extensions<'db>(db: &'db dyn Db, unit: SymbolUnit<'db>) -> ModuleExtensions<'db> {
    let mut by_receiver: FxHashMap<Name<'db>, Vec<u32>> = FxHashMap::default();
    for (at, (_, member)) in source_members_in_unit(db, unit).iter().enumerate() {
        if member.is_extension
            && let Some(source) = db.lookup_file(member.file)
            && let Some(receiver) = declared_receiver(db, source, member.item_index)
        {
            by_receiver
                .entry(Name::new(db, receiver))
                .or_default()
                .push(at as u32);
        }
    }
    ModuleExtensions { by_receiver }
}

/// The receiver key of the extension at `item_index` of `file`, or `None`
/// when its receiver names no class, which leaves it with no value to be
/// called on.
fn declared_receiver(db: &dyn Db, file: SourceFile, item_index: u32) -> Option<SmolStr> {
    let (receiver, type_params) = match item_tree(db, file).items.get(item_index as usize)? {
        Item::Function(f) => (f.receiver_type.as_ref()?, &f.type_params),
        Item::Property(p) => (p.receiver_type.as_ref()?, &p.type_params),
        _ => return None,
    };
    erased_receiver(db, file, receiver, type_params)
}

/// The class `receiver` erases to, spelled as the archive tables spell it:
/// a type parameter is `kotlin.Any`, whatever its bound.
fn erased_receiver(
    db: &dyn Db,
    file: SourceFile,
    receiver: &TypeRef,
    type_params: &[TypeParam],
) -> Option<SmolStr> {
    match receiver.unannotated() {
        TypeRef::DefinitelyNonNull(inner) => erased_receiver(db, file, inner, type_params),
        TypeRef::Named {
            qualifier, name, ..
        } if qualifier.is_empty() && type_params.iter().any(|p| p.name == *name) => {
            Some(SmolStr::new_static(ANY_RECEIVER))
        }
        named => {
            let class = class_named(
                db,
                crate::TypeScope::in_classes(db, file.file_id(db), &[]),
                named,
            )?;
            Some(receiver_key(db, class))
        }
    }
}

/// The key `class` has as an extension receiver, the one its name has in the
/// archive tables too ([`vlie_metadata_kotlin::receiver_key`]). A file without the
/// standard library resolves `String` to `java.lang.String`, and the
/// extension is on `kotlin.String` all the same.
pub fn receiver_key(db: &dyn Db, class: TypeId<'_>) -> SmolStr {
    vlie_metadata_kotlin::receiver_key(&class_source_name(db, class))
}

/// The qualified name of `class` as source spells it,
/// `java.util.Map.Entry`.
pub fn class_source_name(db: &dyn Db, class: TypeId<'_>) -> SmolStr {
    let fqn = class.fqn(db);
    let classes = fqn.class_path.join(".");
    if fqn.package.is_empty() {
        SmolStr::from(classes)
    } else {
        format_smolstr!("{}.{classes}", fqn.package)
    }
}

/// Visible source callables with each uniquely matched expect/actual pair
/// represented by one declaration.
pub fn source_package_members<'db>(
    db: &'db dyn Db,
    from: FileId,
    package: &str,
    name: &str,
) -> Vec<SourceTopLevel<'db>> {
    let mut members = vlie_workspace_type_index::source_package_members(db, from, package, name);
    members.retain(|member| !source_callable_is_represented(db, from, *member));
    members
}

/// Whether another callable represents this member in the reader's scope.
pub fn source_callable_is_represented(
    db: &dyn Db,
    from: FileId,
    member: SourceTopLevel<'_>,
) -> bool {
    member
        .paired_ast_id()
        .is_some_and(|id| top_level_callable_is_represented(db, from, member.file, id))
}

/// Whether another declaration represents this callable in the reader's
/// scope. The expected function supplies its default parameters when it is
/// accessible; the actual property supplies its getter and setter. Distinct
/// actual implementations that are both visible remain distinct candidates.
pub fn top_level_callable_is_represented(
    db: &dyn Db,
    from: FileId,
    file: FileId,
    ast_id: FileAstId,
) -> bool {
    let file = vlie_salsa::declaring_file(db, file);
    let Some(table) = db.file_compilations() else {
        return false;
    };
    if table.refinement(db).is_empty() {
        return false;
    }
    let pairs = actual_expect_pairs(db);
    let key = (file, ast_id.0);
    let Some(&group) = pairs.by_declaration.get(&key) else {
        return false;
    };
    let pair = &pairs.groups[group];
    let mut actuals = pair
        .actuals
        .iter()
        .filter(|actual| actual.accessible(db, from));
    let Some(actual) = actuals.next() else {
        return false;
    };
    if actuals.next().is_some() {
        return false;
    }
    let representative = match pair.kind {
        ExpectActualKind::Function if pair.expected.accessible(db, from) => &pair.expected,
        _ => actual,
    };
    key != representative.id
}

type CallableId = (FileId, u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CallableDeclaration {
    id: CallableId,
    visibility: Visibility,
}

impl CallableDeclaration {
    fn of(decl: &vlie_item_tree::expect_actual::ExpectActualDecl) -> Self {
        Self {
            id: (decl.file, decl.ast_id.0),
            visibility: decl.visibility,
        }
    }

    fn accessible(&self, db: &dyn Db, from: FileId) -> bool {
        let file = self.id.0;
        compilation_sees(db, from, file)
            && match self.visibility {
                Visibility::Private => vlie_salsa::same_declaring_file(db, from, file),
                Visibility::Internal => vlie_salsa::can_read_internal(db, from, file),
                _ => true,
            }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct CallablePair {
    kind: ExpectActualKind,
    expected: CallableDeclaration,
    actuals: Vec<CallableDeclaration>,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct ActualExpectPairs {
    by_declaration: FxHashMap<CallableId, usize>,
    groups: Vec<CallablePair>,
}

/// The potential pairs of source callables, built once from the same
/// resolved signatures as navigation and expect/actual checking.
#[salsa::tracked(returns(ref))]
fn actual_expect_pairs(db: &dyn Db) -> ActualExpectPairs {
    let declarations = workspace_expect_actual_index(db);
    let top_level = |decl: &&vlie_item_tree::expect_actual::ExpectActualDecl| {
        decl.owners.is_empty() && decl.kind != ExpectActualKind::Class && decl.compilation.is_some()
    };
    let mut expected = FxHashMap::<_, Vec<_>>::default();
    for decl in declarations
        .iter()
        .filter(top_level)
        .filter(|d| d.is_expect)
    {
        expected.entry(decl.match_key()).or_default().push(decl);
    }
    let mut pairs = ActualExpectPairs::default();
    for actual in declarations
        .iter()
        .filter(top_level)
        .filter(|d| !d.is_expect)
    {
        let Some(matches) = expected.get(&actual.match_key()) else {
            continue;
        };
        let mut matches = matches.iter().filter(|expect| {
            crate::declaration_resolver::expect_actual_matches(db, actual, expect)
        });
        let Some(expect) = matches.next() else {
            continue;
        };
        if matches.next().is_some() {
            continue;
        }
        let kind = expect.kind;
        let expected = CallableDeclaration::of(expect);
        let actual = CallableDeclaration::of(actual);
        let group = *pairs.by_declaration.entry(expected.id).or_insert_with(|| {
            let group = pairs.groups.len();
            pairs.groups.push(CallablePair {
                kind,
                expected,
                actuals: Vec::new(),
            });
            group
        });
        pairs.groups[group].actuals.push(actual);
        pairs.by_declaration.insert(actual.id, group);
    }
    pairs
}
