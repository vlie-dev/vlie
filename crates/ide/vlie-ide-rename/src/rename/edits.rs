// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use salsa::Database as _;
use vlie_parse_queries::ast::java::make::NameContext;
use vlie_syntax_kind::SyntaxKind;

use super::*;

/// Add the edits that rename `target`, whose rename starts in `file`, to
/// `transaction`, except those of the names in `edited`. `targets` are all
/// that the rename changes; the first, the getter of two accessors, decides
/// the new name of a property that both spell.
pub(super) fn rename_uses<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    target: &Renamed<'db>,
    targets: &[Renamed<'db>],
    names: &FamilyNames<'db>,
    edited: &mut FxHashSet<(FileId, TextRange)>,
    transaction: &mut RefactoringTransaction,
) -> Result<(), RenameError> {
    let Renamed {
        symbol,
        family,
        new_name,
        spellings,
    } = target;
    let view = symbol_view(db, file);
    let mut ranges: Vec<_> = renamed_references(db, view, family)
        .map(|(r, resolved)| (r.file, r.range, resolved))
        .collect();
    // Find references includes only the selected declaration. Add the
    // declarations of every override, including siblings in other modules.
    for other in family {
        if other != symbol
            && let Some(target) = def_target(db, other)
        {
            ranges.push((target.file, target.focus_range, *other));
        }
    }
    let mut file_rename = None;
    if let DefKind::Type(tid) = symbol {
        for constructor in constructors(db, view, *tid) {
            if let Some(target) = def_target(db, &DefKind::Constructor(constructor))
                && db
                    .lookup_file(target.file)
                    .is_some_and(|file| file.language(db) == Language::Java)
            {
                ranges.push((target.file, target.focus_range, *symbol));
            }
        }
        file_rename = class_file_rename(db, *tid, new_name);
    }
    ranges.sort_by_key(|(f, r, _)| (*f, r.start(), r.end()));
    ranges.dedup_by_key(|(f, r, _)| (*f, *r));
    let shadowed = family
        .iter()
        .find(|m| matches!(m, DefKind::Property(_)))
        .unwrap_or(symbol);
    let mut positions = Vec::new();
    for group in ranges.chunk_by(|a, b| a.0 == b.0) {
        db.unwind_if_revision_cancelled();
        if !matches!(shadowed, DefKind::Property(_)) {
            positions.extend(group.iter().map(|&(file, range, _)| (file, range)));
            continue;
        }
        let file = group[0].0;
        let Some(source) = db.lookup_file(file) else {
            continue;
        };
        if source.language(db) == Language::Java {
            continue;
        }
        let mut root = None;
        for (i, &(_, range, member)) in group.iter().enumerate() {
            if i.is_multiple_of(1024) {
                db.unwind_if_revision_cancelled();
            }
            if matches!(member, DefKind::Property(_)) {
                positions.push((file, range));
                continue;
            }
            let root =
                root.get_or_insert_with(|| vlie_parse_queries::queries::full_cst(db, source).cst());
            if crate::navigation::identifier_at(root, range.start())
                .is_some_and(|token| use_site(db, source, &token) == UseSite::KotlinProperty)
            {
                positions.push((file, range));
            }
        }
    }
    let taken = names.after(shadowed);
    if let Some(existing) = shadowing(db, shadowed, taken, &positions)
        .or_else(|| hiding(db, view, shadowed, taken, &positions))
    {
        return Err(RenameError::Conflict {
            conflicting_with: existing,
        });
    }
    for group in ranges.chunk_by(|a, b| a.0 == b.0) {
        db.unwind_if_revision_cancelled();
        let id = group[0].0;
        if db.rename_options().rename_in_strings_and_comments
            && let Some(source) = db.lookup_file(id)
        {
            text_occurrences(
                db,
                source,
                symbol,
                spellings.own(),
                new_name,
                edited,
                transaction,
            )?;
        }
    }
    let getter = targets.first().ok_or(RenameError::NoSymbol)?;
    let aliases = alias_uses(db, &ranges, family)?;
    for group in ranges.chunk_by(|a, b| a.0 == b.0) {
        db.unwind_if_revision_cancelled();
        let file = group[0].0;
        // A reference in a file the workspace no longer has refuses the
        // whole rename, which a skipped file would leave half done.
        let source = db
            .lookup_file(file)
            .ok_or(RenameError::Edit(TransactionError::MissingFile(file)))?;
        let root = vlie_parse_queries::SyntaxNode::new_root(
            vlie_parse_queries::queries::full_cst(db, source)
                .green()
                .clone(),
        );
        for (i, &(_, range, resolved)) in group.iter().enumerate() {
            if i.is_multiple_of(1024) {
                db.unwind_if_revision_cancelled();
            }
            if aliases.contains(&(file, range)) {
                continue;
            }
            if !edited.insert((file, range)) {
                continue;
            }
            let spelled = source
                .content(db)
                .get(usize::from(range.start())..usize::from(range.end()))
                .unwrap_or_default()
                .to_owned();
            let site = match crate::navigation::identifier_at(&root, range.start()) {
                Some(token) => use_site(db, source, &token),
                None if source.language(db) == Language::Java => UseSite::Java,
                // The Kotlin short-template reference has a name range but no
                // identifier token; it reads the value of the property.
                None => UseSite::KotlinProperty,
            };
            let member_spellings;
            let use_spellings = if resolved == *symbol {
                spellings
            } else {
                member_spellings = Spellings::of(db, &resolved).ok_or(RenameError::NoSymbol)?;
                &member_spellings
            };
            // Both accessors spell a property, so it takes one name: that of the
            // Kotlin property in the family, or else the one the getter gives.
            let as_property = site == UseSite::KotlinProperty;
            let renamed = if as_property
                && use_spellings.names_property(&spelled)
                && let Some(property) = names.property()
            {
                Ok(Some(property.clone()))
            } else if as_property && getter.spellings.names_property(&spelled) {
                getter.spellings.after(&spelled, site, &getter.new_name)
            } else {
                use_spellings.after(&spelled, site, names.after(&resolved))
            };
            // A pinned JVM name keeps its text, so its range gets no edit.
            let Some(text) = renamed.map_err(|reason| RenameError::NotRenamable { reason })? else {
                continue;
            };
            let slot = name_slot(&root, range, symbol);
            let text = spelled_in(db, source, slot, text)?;
            let (range, text) = match kept_import(db, source, &root, range, targets) {
                Some(import) => import.beside(source.content(db), range, &text),
                None => (range, text),
            };
            transaction
                .edit(db, file, range, text)
                .map_err(RenameError::Edit)?;
        }
    }
    if let Some((file, name)) = file_rename {
        // The file's new name renames its facade class, which Java names.
        if let Some(source) = db.lookup_file(file) {
            for (file, range, text) in facade_edits(db, source, &name) {
                transaction
                    .edit(db, file, range, text)
                    .map_err(RenameError::Edit)?;
            }
        }
        transaction.move_file(file, name);
    }
    Ok(())
}

/// What the grammar of a Java file takes at the name at `range`, a use of
/// `symbol`.
pub fn name_slot(
    root: &vlie_parse_queries::SyntaxNode,
    range: TextRange,
    symbol: &DefKind<'_>,
) -> NameContext {
    if matches!(symbol, DefKind::Type(_)) {
        return NameContext::Type;
    }
    // `f(..)` is a call of a name. `a.f(..)` calls a member access, and
    // `a.<T>f(..)` holds the qualifier itself.
    let call = crate::navigation::identifier_at(root, range.start())
        .and_then(|token| {
            token
                .parent_ancestors()
                .find(|n| !matches!(n.kind(), SyntaxKind::NAME_REF | SyntaxKind::NAME_EXPR))
        })
        .filter(|node| node.kind() == SyntaxKind::CALL_EXPR);
    let called = call.is_some_and(|call| {
        !call
            .children_with_tokens()
            .any(|child| child.kind() == SyntaxKind::DOT)
    });
    if called {
        NameContext::UnqualifiedMethod
    } else {
        NameContext::Ordinary
    }
}

/// The name `name` as `source` writes it in `slot`: in backticks where Kotlin
/// needs them. Java has no such form, so a name that the release of the file
/// can't spell there refuses the rename.
fn spelled_in(
    db: &dyn Db,
    source: SourceFile,
    slot: NameContext,
    name: SmolStr,
) -> Result<SmolStr, RenameError> {
    if source.language(db) != Language::Java {
        return Ok(kotlin_quoted(&name).map_or(name, SmolStr::from));
    }
    if is_plain_identifier(&name, Language::Java) && fits_java_slot(db, source, slot, &name) {
        return Ok(name);
    }
    Err(RenameError::NotRenamable {
        reason: match slot {
            NameContext::UnqualifiedMethod if name == "yield" => {
                "to `yield`, which no unqualified Java call can name"
            }
            _ => "to a name a Java use can't spell",
        },
    })
}

/// The ranges of `ranges` written through an import alias, `Bar` of
/// `import a.Foo as Bar`, which keep their text: the alias still names what
/// is renamed. An import's own path and a declaration of `family` never are,
/// and neither is a qualified name unless it calls an extension, which only
/// the alias can do by that spelling on a receiver.
fn alias_uses<'db>(
    db: &'db dyn Db,
    ranges: &[(FileId, TextRange, DefKind<'db>)],
    family: &[DefKind<'db>],
) -> Result<FxHashSet<(FileId, TextRange)>, RenameError> {
    let declarations: FxHashSet<(FileId, TextRange)> = family
        .iter()
        .filter_map(|member| def_target(db, member))
        .map(|target| (target.file, target.focus_range))
        .collect();
    let mut kept = FxHashSet::default();
    for group in ranges.chunk_by(|a, b| a.0 == b.0) {
        db.unwind_if_revision_cancelled();
        let id = group[0].0;
        let source = db
            .lookup_file(id)
            .ok_or(RenameError::Edit(TransactionError::MissingFile(id)))?;
        if !source.language(db).is_kotlin() {
            continue;
        }
        let root = vlie_parse_queries::queries::full_cst(db, source).cst();
        let token_at = |range: TextRange| crate::navigation::identifier_at(&root, range.start());
        let import_of = |token: &vlie_parse_queries::SyntaxToken| {
            token
                .parent_ancestors()
                .find(|n| n.kind() == SyntaxKind::KT_IMPORT_DIRECTIVE)
        };
        let aliases: FxHashSet<SmolStr> = group
            .iter()
            .filter_map(|&(_, range, _)| import_of(&token_at(range)?))
            .filter_map(|import| import_alias(&import))
            .collect();
        if aliases.is_empty() {
            continue;
        }
        for (i, &(_, range, member)) in group.iter().enumerate() {
            if i.is_multiple_of(1024) {
                db.unwind_if_revision_cancelled();
            }
            if declarations.contains(&(id, range)) {
                continue;
            }
            // A short template entry has no identifier token.
            let token = token_at(range);
            if token.as_ref().and_then(import_of).is_some() {
                continue;
            }
            let spelled = source
                .content(db)
                .get(std::ops::Range::<usize>::from(range))
                .map(vlie_parse_queries::identifier_name);
            if !spelled.is_some_and(|text| aliases.contains(text)) {
                continue;
            }
            let qualified = token.is_some_and(|token| !is_simple_name(&token));
            let extension = matches!(member, DefKind::Function(m) | DefKind::Property(m)
                if crate::target::extension_receiver(db, m).is_some());
            if !qualified || extension {
                kept.insert((id, range));
            }
        }
    }
    Ok(kept)
}

/// The name after the `as` of the Kotlin import directive `import`.
fn import_alias(import: &vlie_parse_queries::SyntaxNode) -> Option<SmolStr> {
    let mut tokens = import
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|t| !t.kind().is_trivia());
    tokens.find(|t| t.kind() == SyntaxKind::KT_AS_KW)?;
    let name = tokens.next()?;
    Some(vlie_parse_queries::identifier_name(name.text()).into())
}

/// An import directive that stays as it is, because it also names a
/// declaration that keeps its name, such as another overload.
struct KeptImport(TextRange);

impl KeptImport {
    /// The insertion after the directive of a copy of it in which the name at
    /// `range` is `name`.
    fn beside(&self, content: &str, range: TextRange, name: &str) -> (TextRange, SmolStr) {
        let KeptImport(import) = *self;
        let slice = |from: TextSize, to: TextSize| {
            content
                .get(usize::from(from)..usize::from(to))
                .unwrap_or_default()
        };
        let line_break = vlie_formatter::line_ending(content);
        let copy = format!(
            "{line_break}{}{name}{}",
            slice(import.start(), range.start()),
            slice(range.end(), import.end())
        );
        (TextRange::empty(import.end()), copy.into())
    }
}

/// The import directive whose imported name is at `range`, when it also
/// names a declaration that `renamed` doesn't hold, so it has to stay.
fn kept_import(
    db: &dyn Db,
    source: SourceFile,
    root: &vlie_parse_queries::SyntaxNode,
    range: TextRange,
    targets: &[Renamed<'_>],
) -> Option<KeptImport> {
    let token = crate::navigation::identifier_at(root, range.start())?;
    let import = token.parent_ancestors().find(|n| {
        matches!(
            n.kind(),
            SyntaxKind::IMPORT_DECL | SyntaxKind::KT_IMPORT_DIRECTIVE
        )
    })?;
    let segments = crate::navigation::name_segments(&import);
    if segments.last() != Some(&token) {
        return None;
    }
    let others = crate::navigation::imported_callables(db, source, &segments)
        .iter()
        .any(|named| {
            !targets
                .iter()
                .any(|target| target.symbol == *named || target.family.contains(named))
        });
    if !others {
        return None;
    }
    // The directive's node can end in the trivia before the next one.
    let last = import
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|t| !t.kind().is_trivia())
        .last()?;
    let first = import
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .find(|t| !t.kind().is_trivia())?;
    Some(KeptImport(TextRange::new(
        first.text_range().start(),
        last.text_range().end(),
    )))
}
