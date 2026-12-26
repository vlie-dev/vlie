// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

/// Add the edits that rename `target`, whose rename starts in `file`, to
/// `transaction`, except those of the names in `edited`. `getter` is the
/// first target, which decides the new name of a property that both spell.
pub(super) fn rename_uses<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    target: &Renamed<'db>,
    getter: &Renamed<'db>,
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
    let mut ranges: Vec<_> = renamed_references(db, view, *symbol)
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
    ranges.sort_by_key(|(f, r, _)| (*f, r.start()));
    ranges.dedup_by_key(|(f, r, _)| (*f, *r));
    let shadowed = family
        .iter()
        .find(|m| matches!(m, DefKind::Property(_)))
        .unwrap_or(symbol);
    let positions: Vec<_> = ranges
        .iter()
        .filter(|&&(file, range, member)| {
            if !matches!(shadowed, DefKind::Property(_)) {
                return true;
            }
            let Some(source) = db.lookup_file(file) else {
                return false;
            };
            if source.language(db) == Language::Java {
                return false;
            }
            if matches!(member, DefKind::Property(_)) {
                return true;
            }
            let root = vlie_parser::queries::full_cst(db, source).cst();
            crate::navigation::identifier_at(&root, range.start())
                .is_some_and(|token| use_site(db, source, &token) == UseSite::KotlinProperty)
        })
        .map(|&(file, range, _)| (file, range))
        .collect();
    if let Some(existing) = shadowing(db, shadowed, names.after(shadowed), &positions) {
        return Err(RenameError::Conflict {
            conflicting_with: existing,
        });
    }
    for group in ranges.chunk_by(|a, b| a.0 == b.0) {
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
    for (file, range, resolved) in ranges {
        if !edited.insert((file, range)) {
            continue;
        }
        // A reference in a file the workspace no longer has refuses the
        // whole rename, which a skipped file would leave half done.
        let source = db
            .lookup_file(file)
            .ok_or(RenameError::Edit(TransactionError::MissingFile(file)))?;
        let spelled = source
            .content(db)
            .get(usize::from(range.start())..usize::from(range.end()))
            .unwrap_or_default()
            .to_owned();
        let root = vlie_parser::SyntaxNode::new_root(
            vlie_parser::queries::full_cst(db, source).green().clone(),
        );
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
        transaction
            .edit(db, file, range, text)
            .map_err(RenameError::Edit)?;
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
