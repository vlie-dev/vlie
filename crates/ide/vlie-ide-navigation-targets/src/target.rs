// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Protocol-independent declaration targets.

pub mod library;

pub use library::{indexed_declarations, top_level_class};

use rowan::TextSize;
use rustc_hash::FxHashSet;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::DefKind;
use vlie_parse_queries::LineIndex;
use vlie_salsa::{AvailabilityLevel, Db, DeclOrigin, SourceFile, TypeId, VlieDatabase};

use crate::navigation::{NavTarget, def_name, def_target, symbol_at_level};
use vlie_analysis_symbols::symbol::owner_of;

/// The declaration selected in the current database revision.
pub type Resolved<'db> = DefKind<'db>;

/// A matching declaration and a target that selects it independently.
#[derive(Clone, PartialEq, Eq)]
pub struct Candidate<'db> {
    /// The matching declaration.
    pub declaration: Resolved<'db>,
    /// Its canonical target.
    pub target: String,
}

impl std::fmt::Debug for Candidate<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Candidate")
            .field("target", &self.target)
            .finish_non_exhaustive()
    }
}

/// Why a target could not select one declaration.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TargetError<'db> {
    /// The target is malformed.
    #[error("invalid declaration target")]
    Invalid,
    /// No declaration matches.
    #[error("declaration target not found")]
    NotFound,
    /// More than one declaration matches.
    #[error("ambiguous declaration target")]
    Ambiguous(Vec<Candidate<'db>>),
    /// A declaration has no unique spelling in the current snapshot.
    #[error("declaration has no unambiguous target")]
    Unnameable,
}

/// Resolve a position (one-based line and Unicode scalar column), file name,
/// qualified declaration name, or unique simple name.
///
/// # Errors
///
/// Returns `Invalid` for malformed targets, `NotFound` when no supported
/// declaration matches, `Ambiguous` with independently named candidates for
/// multiple matches, or `Unnameable` if a declaration cannot be printed uniquely.
pub fn resolve_target<'db>(
    db: &'db VlieDatabase,
    target: &str,
) -> Result<Resolved<'db>, TargetError<'db>> {
    let matches = matching(db, db.availability(), target)?;
    match matches.as_slice() {
        [] => Err(TargetError::NotFound),
        [decl] => {
            canonical_target(db, *decl)?;
            Ok(*decl)
        }
        _ => {
            let mut candidates: Vec<_> = matches
                .into_iter()
                .map(|declaration| {
                    Ok(Candidate {
                        target: canonical_target(db, declaration)?,
                        declaration,
                    })
                })
                .collect::<Result<Vec<_>, TargetError<'db>>>()?;
            candidates.sort_by(|a, b| a.target.cmp(&b.target));
            Err(TargetError::Ambiguous(candidates))
        }
    }
}

/// Resolve a target relative to a workspace's logical root, and present any
/// ambiguous candidates relative to the same root.
pub fn resolve_target_in_root<'db>(
    db: &'db VlieDatabase,
    root: &str,
    target: &str,
) -> Result<Resolved<'db>, TargetError<'db>> {
    let target = target.trim();
    let prefix = format!("{}/", root.trim_end_matches('/'));
    let path = target.rsplit_once("::").map(|(path, _)| path).or_else(|| {
        let (rest, _) = target.rsplit_once(':')?;
        let (path, _) = rest.rsplit_once(':')?;
        Some(path)
    });
    let full = if !root.is_empty()
        && path.is_some_and(|path| {
            !path.is_empty() && vlie_core::path::RootSpelling::of(path).is_none()
        }) {
        format!("{prefix}{target}")
    } else {
        target.to_owned()
    };
    resolve_target(db, &full).map_err(|error| match error {
        TargetError::Ambiguous(mut candidates) => {
            for candidate in &mut candidates {
                if !root.is_empty()
                    && let Some(relative) = candidate.target.strip_prefix(&prefix)
                {
                    candidate.target = relative.to_owned();
                }
            }
            TargetError::Ambiguous(candidates)
        }
        error => error,
    })
}

fn qualify(package: &str, name: &str) -> String {
    if package.is_empty() {
        name.to_owned()
    } else {
        format!("{package}.{name}")
    }
}

/// The qualified name of a source alias, from the declaring file and owner.
pub fn source_alias_name<'db>(
    db: &'db dyn Db,
    loc: vlie_declaration_index::TypeAliasLoc<'db>,
) -> Option<String> {
    let (file, alias) = vlie_declarations_kotlin::source_alias_item(db, loc)?;
    let owner = match loc {
        vlie_declaration_index::TypeAliasLoc::Member { owner, .. } => {
            let fqn = owner.fqn(db);
            qualify(&fqn.package, &fqn.class_path.join("."))
        }
        _ => vlie_item_tree::queries::file_header(db, db.lookup_file(file)?)
            .package
            .as_ref()
            .map(|package| {
                package
                    .segments()
                    .iter()
                    .map(vlie_item_tree::Name::as_str)
                    .collect::<Vec<_>>()
                    .join(".")
            })
            .unwrap_or_default(),
    };
    Some(qualify(&owner, alias.name.as_str()))
}

/// The alias selected by the source spelling stored in its symbol identity.
/// An identity names a declaration, which the headers settle, so it means the
/// same at every availability level and inside a tracked query.
pub fn resolve_alias<'db>(db: &'db dyn Db, target: &str) -> Option<Resolved<'db>> {
    let mut found = matching(db, AvailabilityLevel::FullyParsed, target)
        .ok()?
        .into_iter()
        .filter(|symbol| matches!(symbol, DefKind::TypeAlias(_)));
    let alias = found.next()?;
    found.next().is_none().then_some(alias)
}

pub fn forms<'db>(db: &'db dyn Db, decl: Resolved<'db>) -> Vec<String> {
    if let DefKind::TypeAlias(loc) = decl {
        if let Some(name) = source_alias_name(db, loc) {
            return vec![name.clone(), format!("{name}@typealias")];
        }
        let Some(model) =
            vlie_extension_declarations::alias_declaration(db, ClassViewKey::POOL, loc)
        else {
            return Vec::new();
        };
        let owner_name = |owner: TypeId<'db>| {
            let fqn = owner.fqn(db);
            qualify(&fqn.package, &fqn.class_path.join("."))
        };
        let package = match loc {
            vlie_declaration_index::TypeAliasLoc::Library { facade, .. }
                if !vlie_declaration_index::type_decl_in(db, ClassViewKey::POOL, facade)
                    .is_kotlin_file_facade(db) =>
            {
                owner_name(facade)
            }
            _ => model.package.to_string(),
        };
        let mut names = vec![qualify(&package, &model.name)];
        if let vlie_declaration_index::TypeAliasLoc::Library { facade, .. } = loc {
            names.push(format!("{}#{}", owner_name(facade), model.name));
        }
        names.extend(
            names
                .iter()
                .map(|name| format!("{name}@typealias"))
                .collect::<Vec<_>>(),
        );
        return names;
    }
    let Some(owner) = owner_of(&decl) else {
        return Vec::new();
    };
    let fqn = owner.fqn(db);
    let source = match owner.origin(db) {
        DeclOrigin::Source(file) => db.lookup_file(file),
        _ => None,
    };
    let dotted = qualify(&fqn.package, &fqn.class_path.join("."));
    let binary = qualify(&fqn.package, &fqn.class_path.join("$"));
    let internal = if fqn.package.is_empty() {
        fqn.class_path.join("$")
    } else {
        format!(
            "{}/{}",
            fqn.package.replace('.', "/"),
            fqn.class_path.join("$")
        )
    };
    if matches!(decl, DefKind::Type(_)) {
        return if source.is_some() {
            vec![dotted, binary]
        } else {
            vec![binary, dotted, internal]
        };
    }
    let Some(name) = target_name(db, decl) else {
        return Vec::new();
    };
    let name = name.as_str();
    let mut names = if source.is_some() {
        vec![format!("{dotted}#{name}"), format!("{binary}#{name}")]
    } else {
        vec![
            format!("{binary}#{name}"),
            format!("{dotted}#{name}"),
            format!("{internal}#{name}"),
        ]
    };
    if source.is_some_and(|file| vlie_declaration_index::source_facade(db, file) == Some(owner)) {
        names.insert(0, qualify(&fqn.package, name));
    }
    if source.is_none() {
        names.extend(library::aliases(db, decl, name));
    }
    let kotlin = source.is_some_and(|file| {
        matches!(
            file.language(db),
            vlie_salsa::Language::Kotlin | vlie_salsa::Language::KotlinScript
        )
    }) || source.is_none()
        && vlie_declaration_index::type_decl_in(db, ClassViewKey::POOL, owner).is_kotlin_class(db);
    if let DefKind::Field(_) = decl {
        names.extend(
            names
                .iter()
                .map(|name| format!("{name}@field"))
                .collect::<Vec<_>>(),
        );
    }
    if let DefKind::Property(member) = decl {
        let properties: Vec<_> = names
            .iter()
            .map(|name| format!("{name}@property"))
            .collect();
        names.extend(properties.iter().cloned());
        if let Some(receiver) = extension_receiver(db, member) {
            let short = compact(&crate::render::source_type_text(&receiver, true));
            let qualified = compact(&qualified_type(db, owner, &receiver, true));
            names.extend(
                properties
                    .iter()
                    .flat_map(|name| [format!("{name}({short})"), format!("{name}({qualified})")]),
            );
        }
    }
    if let DefKind::Function(m) | DefKind::Constructor(m) = decl {
        let params = crate::moniker::param_type_refs(db, ClassViewKey::POOL, owner, m.index);
        let types = params
            .iter()
            .map(|ty| crate::render::source_type_text(ty, kotlin))
            .collect::<Vec<_>>()
            .join(",");
        let qualified = params
            .iter()
            .map(|ty| qualified_type(db, owner, ty, kotlin))
            .collect::<Vec<_>>()
            .join(",");
        let signatures: Vec<_> = [compact(&types), compact(&qualified)]
            .iter()
            .flat_map(|types| names.iter().map(move |name| format!("{name}({types})")))
            .collect();
        names.extend(signatures);
        if let Some((key, _)) = crate::moniker::identity(db, ClassViewKey::POOL, &decl)
            && let Some((_, descriptor)) = key.split_once('(')
        {
            let signatures: Vec<_> = names
                .iter()
                .filter(|name| !name.contains('('))
                .map(|name| format!("{name}({descriptor}"))
                .collect();
            names.extend(signatures);
        }
    }
    names
}

fn target_name<'db>(db: &'db dyn Db, decl: Resolved<'db>) -> Option<smol_str::SmolStr> {
    if matches!(decl, DefKind::Constructor(_)) {
        return Some(vlie_item_tree::CONSTRUCTOR_NAME.into());
    }
    def_name(db, ClassViewKey::POOL, &decl)
}

/// The type `member` extends, when it is a Kotlin extension function or
/// property.
pub fn extension_receiver<'db>(
    db: &'db dyn Db,
    member: vlie_hir_queries::MemberId<'db>,
) -> Option<vlie_item_tree::TypeRef> {
    let DeclOrigin::Source(file) = member.owner.origin(db) else {
        return vlie_declaration_index::type_decl_in(db, ClassViewKey::POOL, member.owner)
            .kotlin_receiver_type(member.index);
    };
    let tree = vlie_item_tree::queries::item_tree(db, db.lookup_file(file)?);
    match vlie_declaration_index::class_item_for_fqn(tree, &member.owner.fqn(db)) {
        Some(class) => match class.members.get(member.index as usize)? {
            vlie_item_tree::MemberItem::Property(property) => property.receiver_type.clone(),
            vlie_item_tree::MemberItem::Method(function) => function.receiver_type.clone(),
            _ => None,
        },
        None => match tree.items.get(member.index as usize)? {
            vlie_item_tree::Item::Property(property) => property.receiver_type.clone(),
            vlie_item_tree::Item::Function(function) => function.receiver_type.clone(),
            _ => None,
        },
    }
}

fn qualified_type<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    ty: &vlie_item_tree::TypeRef,
    kotlin: bool,
) -> String {
    match ty.unannotated() {
        vlie_item_tree::TypeRef::Named { qualifier, .. } => {
            let short = crate::render::source_type_text(ty, kotlin);
            let prefix = crate::moniker::resolve_in(db, owner, ty)
                .map(|id| {
                    let fqn = id.fqn(db);
                    qualify(
                        &fqn.package,
                        &fqn.class_path[..fqn.class_path.len().saturating_sub(1)].join("."),
                    )
                    .trim_end_matches('.')
                    .to_owned()
                })
                .unwrap_or_else(|| {
                    qualifier
                        .iter()
                        .map(|name| name.as_str())
                        .collect::<Vec<_>>()
                        .join(".")
                });
            qualify(&prefix, &short)
        }
        vlie_item_tree::TypeRef::Array { element, .. } if !kotlin => {
            format!("{}[]", qualified_type(db, owner, element, kotlin))
        }
        _ => crate::render::source_type_text(ty, kotlin),
    }
}

fn compact(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

pub fn files(db: &dyn Db) -> impl Iterator<Item = SourceFile> + '_ {
    db.workspace()
        .into_iter()
        .flat_map(move |workspace| workspace.files(db).iter().copied())
        .filter(move |&file| vlie_salsa::declaring_file(db, file) == file)
        .filter_map(move |file| db.lookup_file(file))
}

pub fn position_offset(text: &str, line: usize, column: usize) -> Option<TextSize> {
    let line = u32::try_from(line.checked_sub(1)?).ok()?;
    let column = u32::try_from(column.checked_sub(1)?).ok()?;
    let offset = LineIndex::new(text).scalar_offset(text, line, column)?;
    // A declaration target must point at an actual source character.
    let ch = text.get(offset as usize..)?.chars().next()?;
    (!matches!(ch, '\r' | '\n')).then(|| TextSize::from(offset))
}

/// The offset at which a position target names `decl`, declared at `target`.
/// The supertype name of an anonymous expression resolves to the supertype,
/// so the expression's opening keyword names the anonymous class.
fn position_start<'db>(db: &'db dyn Db, decl: Resolved<'db>, target: &NavTarget) -> TextSize {
    match decl {
        DefKind::Type(ty) if matches!(ty.origin(db), DeclOrigin::Anonymous { .. }) => {
            target.full_range.start()
        }
        _ => target.focus_range.start(),
    }
}

pub fn position_target<'db>(db: &'db dyn Db, decl: Resolved<'db>) -> Option<String> {
    let target = def_target(db, &decl)?;
    let file = db.lookup_file(target.file)?;
    let offset = position_start(db, decl, &target);
    let text = file.content(db);
    let (line, column) = LineIndex::new(text).scalar_line_col(text, offset.into())?;
    let (line, column) = (line + 1, column + 1);
    Some(format!("{}:{line}:{column}", file.path(db)))
}

fn matches_name<'db>(db: &'db dyn Db, decl: Resolved<'db>, query: &str, simple: bool) -> bool {
    (simple && target_name(db, decl).is_some_and(|name| name == query))
        || forms(db, decl).iter().any(|name| name == query)
}

fn source_matches<'db>(
    db: &'db dyn Db,
    level: AvailabilityLevel,
    file: SourceFile,
    query: &str,
    simple: bool,
    out: &mut FxHashSet<Resolved<'db>>,
) {
    let base = name_base(query);
    let leaf = base.rsplit(['.', '#', '$']).next().unwrap_or(base);
    for symbol in vlie_ide_symbol_search::workspace_symbols::file_symbols(db, file).iter() {
        let constructor = leaf == vlie_item_tree::CONSTRUCTOR_NAME;
        if !constructor
            && symbol.name != leaf
            && !base.ends_with(symbol.name.as_str())
            && !matches!(
                symbol.kind,
                crate::SymbolKind::Class
                    | crate::SymbolKind::Interface
                    | crate::SymbolKind::Enum
                    | crate::SymbolKind::Record
                    | crate::SymbolKind::Annotation
                    | crate::SymbolKind::Object
            )
        {
            continue;
        }
        let Some(decl) = declaration_at(db, level, file, symbol.selection_range.start()) else {
            continue;
        };
        if matches_name(db, decl, query, simple) {
            out.insert(decl);
        }
        if let DefKind::Type(owner) = decl {
            for member in vlie_declaration_index::type_decl_in(db, ClassViewKey::POOL, owner)
                .members(db)
                .iter()
            {
                if member.source_location.is_some() {
                    let member = crate::symbol::member_symbol(owner, member);
                    // Each form of a source member holds its name, and
                    // spelling them all takes its parameters' types.
                    if target_name(db, member).is_some_and(|name| query.contains(name.as_str()))
                        && matches_name(db, member, query, simple)
                    {
                        out.insert(member);
                    }
                }
            }
        }
    }
}

// The declaration spelling precedes the optional member-kind selector and
// parameter list. Spaces in names are significant (Kotlin escaped identifiers).
fn name_base(query: &str) -> &str {
    let base = query.split('(').next().unwrap_or(query);
    base.strip_suffix("@field")
        .or_else(|| base.strip_suffix("@property"))
        .or_else(|| base.strip_suffix("@typealias"))
        .unwrap_or(base)
}

fn normalize_query(input: &str) -> String {
    input.split_once('(').map_or_else(
        || input.to_owned(),
        |(name, params)| format!("{name}({}", compact(params)),
    )
}

fn checked_query<'db>(input: &str) -> Result<String, TargetError<'db>> {
    let query = normalize_query(input);
    if query.is_empty() || query.contains('(') != query.ends_with(')') || query.ends_with('#') {
        return Err(TargetError::Invalid);
    }
    Ok(query)
}

/// The workspace file at the logical path `path`.
pub fn source_file(db: &dyn Db, path: &str) -> Option<SourceFile> {
    files(db).find(|file| file.path(db) == path)
}

/// The path, line and column of a `path:line:column` target, or `None` for
/// any other form.
fn split_position<'db>(input: &str) -> Result<Option<(&str, usize, usize)>, TargetError<'db>> {
    if input.contains("::") {
        return Ok(None);
    }
    let Some((rest, column)) = input.rsplit_once(':') else {
        return Ok(None);
    };
    let (path, line) = rest.rsplit_once(':').ok_or(TargetError::Invalid)?;
    let line = line.parse().map_err(|_| TargetError::Invalid)?;
    let column = column.parse().map_err(|_| TargetError::Invalid)?;
    if path.is_empty() || line == 0 || column == 0 {
        return Err(TargetError::Invalid);
    }
    Ok(Some((path, line, column)))
}

/// The file and offset a `path:line:column` target points at, for a query
/// about what is written there, which need not name a declaration. `None`
/// for a target of another form.
///
/// # Errors
///
/// Returns `Invalid` for a malformed position, and `NotFound` when no
/// workspace file has that line and column.
pub fn resolve_position<'db>(
    db: &'db dyn Db,
    target: &str,
) -> Result<Option<(SourceFile, TextSize)>, TargetError<'db>> {
    let Some((path, line, column)) = split_position(target.trim())? else {
        return Ok(None);
    };
    let file = source_file(db, path).ok_or(TargetError::NotFound)?;
    let offset = position_offset(file.content(db), line, column).ok_or(TargetError::NotFound)?;
    Ok(Some((file, offset)))
}

/// Split a file-qualified target into its path and the unchanged suffix.
pub fn target_path(input: &str) -> Option<(&str, &str)> {
    let input = input.trim();
    let path = if let Some((path, _)) = input.rsplit_once("::") {
        path
    } else {
        let (rest, _) = input.rsplit_once(':')?;
        let (path, _) = rest.rsplit_once(':')?;
        path
    };
    (!path.is_empty()).then_some((path, &input[path.len()..]))
}

/// The declaration the name at `offset` declares or names.
pub fn declaration_at_position<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    offset: TextSize,
) -> Option<Resolved<'db>> {
    declaration_at(db, db.availability(), file, offset)
}

fn declaration_at<'db>(
    db: &'db dyn Db,
    level: AvailabilityLevel,
    file: SourceFile,
    offset: TextSize,
) -> Option<Resolved<'db>> {
    // Preserve normal references to the supertype and to members inside
    // the expression. Only the start of its own name selects a local class,
    // and only its opening keyword an anonymous one.
    if let Some(symbol) = symbol_at_level(db, level, file, offset) {
        return Some(symbol);
    }
    if let Some(ty) = crate::navigation::unnamed_companion_at(db, file, offset) {
        return Some(DefKind::Type(ty));
    }
    let decl = DefKind::Type(crate::hierarchy::body_class_at(db, file, offset)?);
    let nav = def_target(db, &decl)?;
    (position_start(db, decl, &nav) == offset).then_some(decl)
}

fn matching<'db>(
    db: &'db dyn Db,
    level: AvailabilityLevel,
    input: &str,
) -> Result<Vec<Resolved<'db>>, TargetError<'db>> {
    let input = input.trim();
    if input.is_empty() {
        return Err(TargetError::Invalid);
    }
    let mut out = FxHashSet::default();
    if let Some((path, name)) = input.rsplit_once("::") {
        if path.is_empty() {
            return Err(TargetError::Invalid);
        }
        let query = checked_query(name)?;
        for (i, file) in files(db).enumerate() {
            if i.is_multiple_of(1024) {
                db.unwind_if_revision_cancelled();
            }
            if file.path(db) == path {
                source_matches(db, level, file, &query, true, &mut out);
            }
        }
    } else if let Some((path, line, column)) = split_position(input)? {
        for (i, file) in files(db).enumerate() {
            if i.is_multiple_of(1024) {
                db.unwind_if_revision_cancelled();
            }
            if file.path(db) == path
                && let Some(offset) = position_offset(file.content(db), line, column)
                && let Some(decl) = declaration_at(db, level, file, offset)
                && !matches!(decl, DefKind::Package(_))
            {
                out.insert(library::declared_part(db, decl));
            }
        }
    } else {
        let query = checked_query(input)?;
        let simple = !query.contains(['.', '#', '/', '$', '(']);
        let base = name_base(&query);
        let mut candidate_files = FxHashSet::default();
        // The outline deliberately omits constructors. A bare `<init>`
        // selects constructors from every declared class.
        if simple && base == vlie_item_tree::CONSTRUCTOR_NAME {
            candidate_files.extend(
                vlie_ide_symbol_search::workspace_symbols::workspace_types(db)
                    .map(|symbol| symbol.file),
            );
        }
        for part in base.rsplit('#').take(2) {
            let name = part.rsplit('.').next().unwrap_or(part);
            candidate_files.extend(vlie_ide_symbol_search::workspace_symbols::declaring_files(
                db, name,
            ));
            if let Some((_, nested)) = name.rsplit_once('$') {
                candidate_files.extend(vlie_ide_symbol_search::workspace_symbols::declaring_files(
                    db, nested,
                ));
            }
        }
        for file in candidate_files
            .into_iter()
            .filter_map(|file| db.lookup_file(file))
        {
            db.unwind_if_revision_cancelled();
            source_matches(db, level, file, &query, simple, &mut out);
        }
        library::matches(db, &query, simple, &mut out);
    }
    Ok(out.into_iter().collect())
}

/// Print a qualified source or binary library target, adding parameters or a
/// file position when required to distinguish declarations.
///
/// # Errors
///
/// Returns `Unnameable` if no supported form resolves uniquely to `decl`.
pub fn canonical_target<'db>(
    db: &'db VlieDatabase,
    decl: Resolved<'db>,
) -> Result<String, TargetError<'db>> {
    let decl = library::declared_part(db, decl);
    let mut names = forms(db, decl);
    // Prefer the qualified source or binary library spelling, then add a
    // written parameter list or JVM descriptor if necessary.
    names.dedup();
    let level = db.availability();
    let unique =
        |target: &str| matching(db, level, target).is_ok_and(|found| found.as_slice() == [decl]);
    if let Some(name) = names.iter().find(|name| unique(name)) {
        return Ok(name.clone());
    }
    if let Some(target) = def_target(db, &decl)
        && let Some(file) = db.lookup_file(target.file)
        && let Some(name) = target_name(db, decl)
    {
        let path = format!("{}::{name}", file.path(db));
        if unique(&path) {
            return Ok(path);
        }
    }
    if let Some(position) = position_target(db, decl)
        && unique(&position)
    {
        return Ok(position);
    }
    Err(TargetError::Unnameable)
}
