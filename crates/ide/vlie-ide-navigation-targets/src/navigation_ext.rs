// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Navigation, declaration, moniker, and hierarchy entry points that resolve
//! into library documents as well as workspace files.

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashSet;
use smol_str::{SmolStr, format_smolstr};
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::{DeclKind, MemberDeclKind};
use vlie_hir_queries::DefKind;
use vlie_item_tree::{ClassKind, Visibility};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TypeId, VlieDatabase};

use vlie_ide_symbol_queries::archive::LibraryDocument;
use vlie_ide_symbol_queries::callables::CallableTarget;
use vlie_ide_symbol_queries::hierarchy::{HierarchyItem, body_class_target, dotted, supertypes};
use vlie_ide_symbol_queries::moniker::{Moniker, MonikerKind, MonikerUnique, identity};
use vlie_ide_symbol_queries::navigation::{
    Destination, NavTarget, callable_symbol, def_location, def_name, identifier_at,
    import_ending_at, imported_class_members, imported_nested_alias, imported_top_level,
    location_target, lookup_symbols, resolve_segments, symbols_at, type_decl,
};
use vlie_ide_symbol_queries::structure::SymbolKind;
use vlie_ide_symbol_queries::symbol::SymbolId;

use vlie_ide_declaration_rendering::library::{destination, destination_in};

pub use crate::hierarchy_calls::{Call, incoming_calls, incoming_calls_in, outgoing_calls};

/// The declaration of the type of the expression or declaration at
/// `offset` (REQ-8607): inside a body the type inference gave the
/// expression around the name, and on a declaration its declared type.
pub fn type_definition(db: &VlieDatabase, file: SourceFile, offset: TextSize) -> Vec<Destination> {
    vlie_ide_symbol_queries::implementation::type_definition_type(db, file, offset)
        .and_then(|t| destination(db, Some(file.file_id(db)), &DefKind::Type(t)))
        .into_iter()
        .collect()
}

/// The definitions of the name at `offset` in `file`, empty when the
/// offset is on no name or the name resolves to nothing declared in the
/// workspace or a library.
pub fn definition(db: &VlieDatabase, file: SourceFile, offset: TextSize) -> Vec<Destination> {
    if db.availability() < vlie_salsa::AvailabilityLevel::FullyParsed {
        return Vec::new();
    }
    let imported = imported_declarations(db, file, offset);
    if !imported.is_empty() {
        return imported;
    }
    destinations(db, file, lookup_symbols(db, file, offset, true))
}

/// Where `symbols`, named in `file`, are declared, each place once.
fn destinations<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    symbols: impl IntoIterator<Item = DefKind<'db>>,
) -> Vec<Destination> {
    let from = Some(file.file_id(db));
    let mut seen = FxHashSet::default();
    symbols
        .into_iter()
        .filter_map(|symbol| destination(db, from, &symbol))
        .filter(|found| seen.insert(destination_key(found)))
        .collect()
}

#[derive(Hash, PartialEq, Eq)]
enum DestinationKey {
    Workspace(NavTarget),
    Library(String, TextRange, TextRange, Option<SymbolId>),
}

fn destination_key(destination: &Destination) -> DestinationKey {
    match destination {
        Destination::Workspace(target) => DestinationKey::Workspace(target.clone()),
        Destination::Library(location) => DestinationKey::Library(
            location.document.path(),
            location.full_range,
            location.focus_range,
            location.symbol.clone(),
        ),
    }
}

/// Every declaration the import whose last name is at `offset` imports.
fn imported_declarations(db: &dyn Db, file: SourceFile, offset: TextSize) -> Vec<Destination> {
    let parse = vlie_parse_queries::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let Some(token) = identifier_at(&root, offset) else {
        return Vec::new();
    };
    let Some(segments) = import_ending_at(&token) else {
        return Vec::new();
    };
    let [qualifier @ .., _] = &segments[..] else {
        return Vec::new();
    };
    let name = vlie_parse_queries::identifier_name(token.text());
    let top_level = imported_top_level(db, file, qualifier, name);
    let alias = imported_nested_alias(db, file, qualifier, name);
    let aliased = alias.is_some()
        || top_level
            .iter()
            .any(|t| matches!(t, CallableTarget::TypeAlias(_)));
    let class = resolve_segments(db, file, &segments, &[]).filter(|_| !aliased);
    let members = imported_class_members(db, file, qualifier, name);
    let top_level = top_level
        .into_iter()
        .map(|target| callable_symbol(db, file, target));
    let symbols = class.map(DefKind::Type).into_iter().chain(members);
    destinations(db, file, symbols.chain(top_level).chain(alias))
}

/// The moniker of the name at `offset` in a library document: the library
/// symbol it declares or names, which the workspace imports (ADR-0458).
pub fn library_moniker(
    db: &dyn Db,
    document: &LibraryDocument,
    offset: TextSize,
) -> Option<Moniker> {
    let (symbol, _) = crate::library::library_symbol_at(db, document, offset)?;
    let view = crate::library::document_view(db, document)?;
    let (identifier, visibility) = identity(db, view, &symbol)?;
    Some(Moniker {
        identifier,
        unique: match visibility {
            Visibility::Public | Visibility::Protected => MonikerUnique::Global,
            _ => MonikerUnique::Document,
        },
        kind: MonikerKind::Import,
    })
}

/// The declaration of the name at `offset`: the `expect` declaration for a
/// Kotlin `actual`, and the definition otherwise (REQ-9834).
pub fn declaration(db: &VlieDatabase, file: SourceFile, offset: TextSize) -> Vec<Destination> {
    if db.availability() < vlie_salsa::AvailabilityLevel::FullyParsed {
        return Vec::new();
    }
    let symbols = symbols_at(db, file, offset);
    let location = symbols
        .first()
        .and_then(|symbol| def_location(db, symbol))
        .filter(|location| {
            db.lookup_file(location.file)
                .is_some_and(|declaring| declaring.language(db).is_kotlin())
        });
    if let Some(location) = location {
        let index = vlie_item_tree::expect_actual::workspace_expect_actual_index(db);
        let actual = index.iter().find(|d| {
            !d.is_expect
                && vlie_salsa::same_declaring_file(db, d.file, location.file)
                && d.ast_id == location.ast_id
        });
        if let Some(actual) = actual {
            let mut seen = FxHashSet::default();
            let expects: Vec<Destination> = index
                .iter()
                .filter(|d| actual.fulfills(d))
                .filter_map(|d| location_target(db, d.file, d.ast_id))
                .filter(|target| seen.insert(target.clone()))
                .map(Destination::Workspace)
                .collect();
            if !expects.is_empty() {
                return expects;
            }
        }
    }
    symbols
        .iter()
        .filter_map(|s| destination(db, Some(file.file_id(db)), s))
        .collect()
}

/// The hierarchy entry of type `tid`, in the workspace or a library.
pub fn type_item(db: &dyn Db, tid: TypeId<'_>) -> Option<HierarchyItem> {
    let fqn = tid.fqn(db);
    if let DeclOrigin::Local { .. } = tid.origin(db) {
        let kind = match vlie_hir_queries::local_class_item(db, tid)?.kind {
            ClassKind::Interface => SymbolKind::Interface,
            ClassKind::Enum => SymbolKind::Enum,
            ClassKind::Record => SymbolKind::Record,
            ClassKind::Object => SymbolKind::Object,
            _ => SymbolKind::Class,
        };
        return Some(HierarchyItem {
            name: fqn.class_path.last()?.clone(),
            kind,
            detail: SmolStr::default(),
            target: Destination::Workspace(body_class_target(db, tid)?),
            symbol: None,
        });
    }
    if let DeclOrigin::Anonymous { .. } = tid.origin(db) {
        let target = body_class_target(db, tid)?;
        let base = db
            .lookup_file(target.file)
            .and_then(|f| {
                f.content(db)
                    .get(
                        usize::from(target.focus_range.start())
                            ..usize::from(target.focus_range.end()),
                    )
                    .map(SmolStr::new)
            })
            .filter(|spelled| spelled != "{")
            .or_else(|| {
                supertypes(db, tid)
                    .first()?
                    .fqn(db)
                    .class_path
                    .last()
                    .cloned()
            })
            .unwrap_or_default();
        return Some(HierarchyItem {
            name: format_smolstr!("<anonymous {base}>"),
            kind: SymbolKind::Class,
            detail: dotted(&fqn),
            target: Destination::Workspace(target),
            symbol: None,
        });
    }
    let target = destination(db, None, &DefKind::Type(tid))?;
    let kind = match type_decl(db, ClassViewKey::POOL, tid).kind(db) {
        DeclKind::Interface | DeclKind::FunInterface => SymbolKind::Interface,
        DeclKind::Enum => SymbolKind::Enum,
        DeclKind::Record => SymbolKind::Record,
        DeclKind::AnnotationDecl => SymbolKind::Annotation,
        DeclKind::Object | DeclKind::CompanionObject => SymbolKind::Object,
        DeclKind::Class | DeclKind::ValueClass | DeclKind::Error => SymbolKind::Class,
    };
    let (name, outer) = fqn.class_path.split_last()?;
    let detail = if outer.is_empty() {
        fqn.package
    } else {
        dotted(&FqName::new(fqn.package, outer.into()))
    };
    Some(HierarchyItem {
        name: name.clone(),
        kind,
        detail,
        target,
        symbol: Some(SymbolId::of(db, &DefKind::Type(tid))?),
    })
}

/// The hierarchy entry of a method, constructor, or of a type or field
/// whose initializer makes a call.
pub fn callable_item(db: &dyn Db, symbol: &DefKind<'_>) -> Option<HierarchyItem> {
    callable_item_in(db, ClassViewKey::POOL, symbol)
}

/// The hierarchy entry of a callable in the class view that supplied it.
pub fn callable_item_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    symbol: &DefKind<'db>,
) -> Option<HierarchyItem> {
    let member = match symbol {
        DefKind::Type(tid) => return type_item(db, *tid),
        DefKind::Local { .. } if crate::hierarchy::is_callable(db, symbol) => {
            return Some(HierarchyItem {
                name: def_name(db, view, symbol)?,
                kind: SymbolKind::Function,
                detail: SmolStr::default(),
                target: Destination::Workspace(crate::navigation::def_target(db, symbol)?),
                symbol: None,
            });
        }

        DefKind::Function(m)
        | DefKind::Constructor(m)
        | DefKind::Field(m)
        | DefKind::Property(m) => *m,
        _ => return None,
    };
    if matches!(
        member.owner.origin_ref(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        let kind = match crate::navigation::body_member_item(db, member)? {
            vlie_item_tree::MemberItem::Method(_) => SymbolKind::Method,
            vlie_item_tree::MemberItem::Constructor(_) => SymbolKind::Constructor,
            vlie_item_tree::MemberItem::Field(_) => SymbolKind::Field,
            vlie_item_tree::MemberItem::Property(_) => SymbolKind::Property,
            vlie_item_tree::MemberItem::EnumConstant(_) => SymbolKind::EnumConstant,
            _ => return None,
        };
        return Some(HierarchyItem {
            name: def_name(db, view, symbol)?,
            kind,
            detail: type_item(db, member.owner)?.name,
            target: Destination::Workspace(crate::navigation::def_target(db, symbol)?),
            symbol: None,
        });
    }
    let decl = type_decl(db, view, member.owner);
    let kind = if decl.is_kotlin_file_facade(db) {
        match symbol {
            DefKind::Property(_) => SymbolKind::Property,
            _ => SymbolKind::Function,
        }
    } else {
        match decl.member(db, member.index)?.kind {
            MemberDeclKind::Method { .. } => SymbolKind::Method,
            MemberDeclKind::Constructor { .. } => SymbolKind::Constructor,
            MemberDeclKind::Field { .. } => SymbolKind::Field,
            MemberDeclKind::Property { .. } => SymbolKind::Property,
            MemberDeclKind::EnumConstant => SymbolKind::EnumConstant,
        }
    };
    let fqn = member.owner.fqn(db);
    Some(HierarchyItem {
        name: def_name(db, view, symbol)?,
        kind,
        detail: if decl.is_kotlin_file_facade(db) {
            fqn.package
        } else {
            dotted(&fqn)
        },
        target: destination_in(db, view, symbol)?,
        symbol: Some(SymbolId::of_in(db, view, symbol)?),
    })
}

/// The declaration selected by a transient call hierarchy item in its original
/// source text. It must still be a body-local item of the requested kind.
pub fn body_callable_at<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    offset: TextSize,
    kind: SymbolKind,
) -> Option<DefKind<'db>> {
    if !crate::semantic(db) {
        return None;
    }
    let class = || crate::hierarchy::body_class_at(db, file, offset);
    let symbol = match kind {
        SymbolKind::Class
        | SymbolKind::Interface
        | SymbolKind::Enum
        | SymbolKind::Record
        | SymbolKind::Annotation
        | SymbolKind::Object => DefKind::Type(class()?),
        SymbolKind::Constructor => {
            if let Some(symbol @ DefKind::Constructor(_)) =
                crate::navigation::symbol_at(db, file, offset)
            {
                symbol
            } else {
                // A primary or default constructor can share the class's
                // selection. Only one constructor may select that name.
                let owner = class()?;
                let members = vlie_hir_queries::local_or_anon_members(db, owner)?;
                let mut candidates = members
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| matches!(item, vlie_item_tree::MemberItem::Constructor(_)))
                    .filter_map(|(index, _)| {
                        let ctor = DefKind::Constructor(vlie_hir_queries::MemberId::new(
                            owner,
                            u32::try_from(index).ok()?,
                        ));
                        (crate::navigation::def_target(db, &ctor)?
                            .focus_range
                            .start()
                            == offset)
                            .then_some(ctor)
                    });
                let first = candidates.next()?;
                if candidates.next().is_some() {
                    return None;
                }
                first
            }
        }
        SymbolKind::Method => match crate::navigation::symbol_at(db, file, offset)? {
            DefKind::Field(field) => {
                DefKind::Function(crate::navigation::body_record_component_members(db, field)?.1?)
            }
            symbol => symbol,
        },
        _ => crate::navigation::symbol_at(db, file, offset)?,
    };
    let item = callable_item_in(db, crate::navigation::symbol_view(db, file), &symbol)?;
    let Destination::Workspace(target) = item.target else {
        return None;
    };
    (item.symbol.is_none()
        && item.kind == kind
        && target.file == file.file_id(db)
        && target.focus_range.start() == offset)
        .then_some(symbol)
}
