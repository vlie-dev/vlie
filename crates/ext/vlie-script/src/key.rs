// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A declaration's identity as owned data.
//!
//! A `DefKind` is interned in one database and borrows from it, so a host
//! value holds a [`Key`] and finds the declaration again on each read.

use rowan::{TextRange, TextSize};
use smol_str::{SmolStr, format_smolstr};
use vlie_core::{FileId, Language};
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::MemberId;
use vlie_ide_navigation_targets::target::{TargetError, canonical_target};
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_salsa::{Db as _, DeclOrigin, FqName, TypeId, VlieDatabase};
use {
    vlie_hir_queries::DefKind,
    vlie_ide_symbol_queries::{Destination, NavTarget, Part, PartKind, SymbolKind},
};

use crate::place::{Place, Position};
use vlie_script_execution::run::Run;

/// What kind of member an index names.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Member {
    Function,
    Field,
    Property,
    Constructor,
    TypeAlias,
}

/// One declaration.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    /// A type, or the member at an index of one.
    Named {
        origin: DeclOrigin,
        fqn: FqName,
        member: Option<(Member, u32)>,
    },
    /// A top-level alias's item slot in its source file.
    Alias { file: FileId, index: u32 },
    /// A part of another declaration's header, by its index in the data
    /// model's list of its kind.
    Part {
        of: Box<Key>,
        part: Part,
        /// The name the data model gives it, an annotation's in full where
        /// the model knows it. The place must spell its last segment: an
        /// extension's member has the place of what it was made for, whose
        /// parts are other ones.
        name: SmolStr,
    },
    /// A declaration only its place names: a local, a lambda's parameter or
    /// an anonymous class.
    Site {
        file: FileId,
        /// Where its name starts.
        start: u32,
        kind: &'static str,
        name: SmolStr,
    },
}

/// The word a script reads for a declaration of `kind`.
pub(crate) fn kind_name(kind: SymbolKind) -> &'static str {
    match kind {
        SymbolKind::Class => "class",
        SymbolKind::Interface => "interface",
        SymbolKind::Enum => "enum",
        SymbolKind::Record => "record",
        SymbolKind::Annotation => "annotation",
        SymbolKind::Object => "object",
        SymbolKind::Method => "method",
        SymbolKind::Constructor => "constructor",
        SymbolKind::Field => "field",
        SymbolKind::Property => "property",
        SymbolKind::EnumConstant => "enum_constant",
        SymbolKind::Function => "function",
        SymbolKind::TypeAlias => "type_alias",
        SymbolKind::Module => "module",
    }
}

impl Key {
    /// The key of `symbol`, or `None` for a package and a declaration with
    /// no place.
    pub(crate) fn of(db: &VlieDatabase, symbol: &DefKind<'_>) -> Option<Key> {
        let named = |owner: TypeId<'_>, member| Key::Named {
            origin: owner.origin(db),
            fqn: owner.fqn(db),
            member,
        };
        let member = |kind, m: &MemberId<'_>| Some(named(m.owner, Some((kind, m.index))));
        match symbol {
            DefKind::Type(tid) => Some(named(*tid, None)),
            DefKind::TypeAlias(loc) => match loc {
                vlie_declaration_index::TypeAliasLoc::Source { file, item_index } => {
                    Some(Key::Alias {
                        file: *file,
                        index: *item_index,
                    })
                }
                vlie_declaration_index::TypeAliasLoc::Member { owner, index } => {
                    Some(named(*owner, Some((Member::TypeAlias, *index))))
                }
                vlie_declaration_index::TypeAliasLoc::Library { facade, index } => {
                    Some(named(*facade, Some((Member::TypeAlias, *index))))
                }
            },
            DefKind::Function(m) => member(Member::Function, m),
            DefKind::Field(m) => member(Member::Field, m),
            DefKind::Property(m) => member(Member::Property, m),
            DefKind::Constructor(m) => member(Member::Constructor, m),
            DefKind::Local { .. } | DefKind::TypeParam { .. } => {
                let Some(Destination::Workspace(target)) =
                    vlie_ide_declaration_rendering::library::destination(db, None, symbol)
                else {
                    return None;
                };
                Key::part_at(db, &target).or_else(|| Key::site(db, &target))
            }
            DefKind::Package(_) => None,
        }
    }

    fn site(db: &VlieDatabase, target: &NavTarget) -> Option<Key> {
        Some(Key::Site {
            file: target.file,
            start: target.focus_range.start().into(),
            kind: "local",
            name: spelled(db, target)?.into(),
        })
    }

    /// The parameter or type parameter of a declaration whose name `target`
    /// marks.
    fn part_at(db: &VlieDatabase, target: &NavTarget) -> Option<Key> {
        let file = db.lookup_file(target.file)?;
        let (owner, part) = vlie_ide_symbol_queries::part_at(db, file, target.focus_range.start())?;
        Some(Key::Part {
            of: Box::new(Key::of(db, &owner)?),
            part,
            name: spelled(db, target)?.into(),
        })
    }

    /// The part of this declaration at `part` in the data model's lists,
    /// which gives it `name`.
    pub(crate) fn part(&self, part: Part, name: SmolStr) -> Key {
        Key::Part {
            of: Box::new(self.clone()),
            part,
            name,
        }
    }

    /// The declaration a header part is of, with the way to the part from
    /// it: two steps for a parameter's annotation.
    fn header(&self) -> (&Key, Vec<Part>) {
        let mut way = Vec::new();
        let mut key = self;
        while let Key::Part { of, part, .. } = key {
            way.push(*part);
            key = of;
        }
        way.reverse();
        (key, way)
    }

    /// Where a header part is written, `None` for any other declaration and
    /// for a part no source file writes.
    fn part_target(&self, db: &VlieDatabase) -> Option<NavTarget> {
        let Key::Part { name, .. } = self else {
            return None;
        };
        let (declaration, way) = self.header();
        let target = vlie_ide_symbol_queries::declaration_part(db, &declaration.symbol(db)?, &way)?;
        let last = name.rsplit('.').next();
        (spelled(db, &target) == last).then_some(target)
    }

    /// Where its name is declared, for a declaration the workspace or a
    /// library writes.
    pub(crate) fn destination(&self, db: &VlieDatabase) -> Option<Destination> {
        match self {
            Key::Part { .. } => self.part_target(db).map(Destination::Workspace),
            _ => vlie_ide_declaration_rendering::library::destination(db, None, &self.symbol(db)?),
        }
    }

    /// The declaration whose name `target` marks.
    pub(crate) fn at(db: &VlieDatabase, target: &NavTarget) -> Option<Key> {
        let file = db.lookup_file(target.file)?;
        let start = target.focus_range.start();
        let symbol = symbol_starting_at(db, file, start)?;
        Key::of(db, &symbol)
    }

    /// The declaration `destination` leads to.
    pub(crate) fn to(db: &VlieDatabase, destination: &Destination) -> Option<Key> {
        match destination {
            Destination::Workspace(target) => Key::at(db, target),
            Destination::Library(library) => Key::of(db, &library.symbol.as_ref()?.resolve(db)?),
        }
    }

    /// The declaration in the snapshot.
    pub(crate) fn symbol<'db>(&self, db: &'db VlieDatabase) -> Option<DefKind<'db>> {
        match self {
            Key::Alias { file, index } => Some(DefKind::TypeAlias(
                vlie_declaration_index::TypeAliasLoc::Source {
                    file: *file,
                    item_index: *index,
                },
            )),
            Key::Named {
                origin,
                fqn,
                member,
            } => {
                let owner = TypeId::new(db, origin.clone(), fqn.clone());
                Some(match member {
                    None => DefKind::Type(owner),
                    Some((kind, index)) => {
                        let id = MemberId::new(owner, *index);
                        match kind {
                            Member::Function => DefKind::Function(id),
                            Member::Field => DefKind::Field(id),
                            Member::Property => DefKind::Property(id),
                            Member::Constructor => DefKind::Constructor(id),
                            Member::TypeAlias => {
                                DefKind::TypeAlias(if *origin == DeclOrigin::Bytecode {
                                    vlie_declaration_index::TypeAliasLoc::Library {
                                        facade: owner,
                                        index: *index,
                                    }
                                } else {
                                    vlie_declaration_index::TypeAliasLoc::Member {
                                        owner,
                                        index: *index,
                                    }
                                })
                            }
                        }
                    }
                })
            }
            // The name written there: a parameter's own binding, or the
            // type an annotation or an import names.
            Key::Part { part, name, .. } => match self.part_target(db) {
                Some(target) => {
                    let file = db.lookup_file(target.file)?;
                    vlie_ide_symbol_queries::symbol_at(db, file, target.focus_range.start())
                }
                // A class file's annotation has its type's full name alone.
                None if part.0 == PartKind::Annotation => {
                    vlie_ide_navigation_targets::target::resolve_target(db, name).ok()
                }
                None => None,
            },
            Key::Site { file, start, .. } => vlie_ide_symbol_queries::symbol_at(
                db,
                db.lookup_file(*file)?,
                TextSize::from(*start),
            ),
        }
    }

    /// Whether it is a type rather than a member, a part or a local.
    pub(crate) fn is_type(&self) -> bool {
        matches!(self, Key::Named { member: None, .. })
    }

    /// The type that declares this member or the declaration this is a part
    /// of. `None` for a type and for a top-level member, whose file facade
    /// isn't written anywhere.
    pub(crate) fn owner(&self, db: &VlieDatabase) -> Option<Key> {
        if let Key::Part { of, .. } = self {
            return Some((**of).clone());
        }
        let Key::Named {
            origin,
            fqn,
            member: Some(_),
        } = self
        else {
            return None;
        };
        let owner = TypeId::new(db, origin.clone(), fqn.clone());
        vlie_extension_declarations::class_declaration(db, ClassViewKey::POOL, owner)?;
        Some(Key::Named {
            origin: origin.clone(),
            fqn: fqn.clone(),
            member: None,
        })
    }

    /// The language that declares it.
    pub(crate) fn language(&self, db: &VlieDatabase) -> Language {
        let file = match self.header().0 {
            Key::Named {
                origin: DeclOrigin::Source(file),
                ..
            }
            | Key::Site { file, .. }
            | Key::Alias { file, .. } => *file,
            // `header` leaves no part.
            Key::Part { .. } => return Language::Unknown,
            Key::Named { origin, fqn, .. } => {
                let owner = TypeId::new(db, origin.clone(), fqn.clone());
                let decl = vlie_declaration_index::type_decl_in(db, ClassViewKey::POOL, owner);
                return if decl.is_kotlin_class(db) {
                    Language::Kotlin
                } else {
                    Language::Java
                };
            }
        };
        db.lookup_file(file)
            .map_or(Language::Java, |file| file.language(db))
    }

    /// A target that selects it in a later run on the same state, or `None`
    /// for a local, which is part of a body, and for a library's parameter.
    ///
    /// A parameter's or type parameter's is its position, and that of an
    /// annotation or an import selects the declaration it names.
    pub(crate) fn target(&self, run: &Run, db: &VlieDatabase) -> Option<SmolStr> {
        if let Key::Part {
            part: (PartKind::Parameter | PartKind::TypeParameter, _),
            ..
        } = self
        {
            let place = self.place(run, db)?;
            return Some(format_smolstr!(
                "{}:{}:{}",
                place.path,
                place.line,
                place.column
            ));
        }
        if matches!(self, Key::Site { .. }) {
            return None;
        }
        let target = canonical_target(db, self.symbol(db)?).ok()?;
        Some(run.shown_path(&target).into())
    }

    /// Where its name is declared.
    pub(crate) fn place(&self, run: &Run, db: &VlieDatabase) -> Option<Place> {
        if let Key::Site {
            file, start, name, ..
        } = self
        {
            let len = TextSize::of(name.as_str());
            let range = TextRange::at(TextSize::from(*start), len);
            return Some(Place::in_file(run, db, db.lookup_file(*file)?, range));
        }
        Place::of(run, db, &self.destination(db)?)
    }

    /// The order of a list: source declarations by path and offset, then
    /// library declarations by binary name (REQ-0787).
    pub(crate) fn order(&self, run: &Run, db: &VlieDatabase) -> Order {
        let target = match self {
            Key::Site { file, start, .. } => {
                let path = db
                    .lookup_file(*file)
                    .map(|f| run.shown_path(f.path(db)).into());
                return Order::Source(path.unwrap_or_default(), *start, SmolStr::default());
            }
            Key::Named {
                origin: DeclOrigin::Source(_),
                ..
            }
            | Key::Part { .. }
            | Key::Alias { .. } => self.destination(db),
            Key::Named { .. } => None,
        };
        let name = self.binary_name(db);
        match target {
            Some(Destination::Workspace(target)) => {
                let path = db
                    .lookup_file(target.file)
                    .map(|f| run.shown_path(f.path(db)).into());
                Order::Source(
                    path.unwrap_or_default(),
                    target.focus_range.start().into(),
                    name,
                )
            }
            _ => Order::Library(name),
        }
    }

    fn binary_name(&self, db: &VlieDatabase) -> SmolStr {
        if let Key::Part { of, part, name } = self {
            let of = of.binary_name(db);
            return format_smolstr!("{of}:{:?}:{:05}:{name}", part.0, part.1);
        }
        let id = self.symbol(db).and_then(|symbol| SymbolId::of(db, &symbol));
        match (id, self) {
            (Some(id), _) => id.index_key(),
            (None, Key::Alias { .. }) => SmolStr::default(),
            (None, Key::Named { fqn, .. }) => fqn.display().as_str().into(),
            (None, Key::Site { name, .. } | Key::Part { name, .. }) => name.clone(),
        }
    }
}

/// Where a declaration stands in a list.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Order {
    Source(SmolStr, u32, SmolStr),
    Library(SmolStr),
}

/// The text at the focus of `target` as a name: a Kotlin escaped identifier
/// without its backticks.
fn spelled<'db>(db: &'db VlieDatabase, target: &NavTarget) -> Option<&'db str> {
    let text = db.lookup_file(target.file)?.content(db);
    let name = text.get(std::ops::Range::from(target.focus_range))?;
    Some(name.trim_matches('`'))
}

/// The symbol whose name starts at `start`, or the anonymous class whose
/// expression does.
fn symbol_starting_at(
    db: &VlieDatabase,
    file: vlie_salsa::SourceFile,
    start: TextSize,
) -> Option<DefKind<'_>> {
    // `new Base() {}` names its base type at the start, so an anonymous
    // class there is told by its own expression.
    if let Some(tid) = vlie_ide_symbol_queries::anonymous_at(db, file, start)
        && let Some(Destination::Workspace(found)) =
            vlie_ide_declaration_rendering::library::destination(db, None, &DefKind::Type(tid))
        && found.focus_range.start() == start
    {
        return Some(DefKind::Type(tid));
    }
    vlie_ide_symbol_queries::symbol_at(db, file, start)
}

/// The declarations `target` selects, or why it selects none: a name, a
/// position with a workspace path, or the target a declaration has.
pub(crate) fn find(run: &Run, db: &VlieDatabase, target: &str) -> Result<Vec<Key>, &'static str> {
    use vlie_ide_navigation_targets::target::resolve_target_in_root;
    let target = target.trim();
    match resolve_target_in_root(db, run.root(), target) {
        Ok(symbol) => Ok(Key::of(db, &symbol).into_iter().collect()),
        // Neither a method's type parameter nor a parameter without a body
        // is a symbol, and both have a position.
        Err(TargetError::NotFound) if target.contains(':') => {
            Ok(part_at_position(run, db, target).into_iter().collect())
        }
        Err(TargetError::Ambiguous(candidates)) => Ok(candidates
            .iter()
            .filter_map(|candidate| Key::of(db, &candidate.declaration))
            .collect()),
        Err(TargetError::NotFound) => Ok(Vec::new()),
        Err(TargetError::Invalid) => Err("isn't a declaration target"),
        Err(TargetError::Unnameable) => Err("selects a declaration no target names"),
    }
}

/// The parameter or type parameter at the position form `path:line:column`.
fn part_at_position(run: &Run, db: &VlieDatabase, target: &str) -> Option<Key> {
    let (rest, column) = target.rsplit_once(':')?;
    let (path, line) = rest.rsplit_once(':')?;
    let position = Position::Characters(
        line.parse().ok().filter(|&line| line > 0)?,
        column.parse().ok().filter(|&column| column > 0)?,
    );
    let ids = db.workspace()?.files(db).iter().copied();
    let file = ids
        .filter(|&id| vlie_salsa::declaring_file(db, id) == id)
        .filter_map(|id| db.lookup_file(id))
        .find(|file| run.shown_path(file.path(db)) == path)?;
    let offset = position.offset(run, db, file)?;
    let (owner, part) = vlie_ide_symbol_queries::part_at(db, file, offset)?;
    let marked = vlie_ide_symbol_queries::declaration_part(db, &owner, &[part])?;
    Key::part_at(db, &marked)
}
