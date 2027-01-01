// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Javadoc and KDoc links to a top-level declaration, or to a member of
//! one, after a move. An import of a class that only a comment names would be
//! an unused one, so a link that loses its simple name spells the package.

use std::borrow::Cow;

use rowan::{TextRange, TextSize};
use rustc_hash::{FxHashMap, FxHashSet};
use salsa::Database as _;
use smol_str::SmolStr;
use vlie_core::FileId;
use vlie_hir_queries::DefKind;
use vlie_salsa::{DeclOrigin, SourceFile};

use super::packages::{Added, Plan, qualified, spelled};
use super::physical_file;
use crate::imports::ImportBlock;
use crate::navigation::{symbol_view, type_decl};

/// Where a declaration that a link names is after the move.
struct Target {
    package: SmolStr,
    name: SmolStr,
}

/// The rewritten start of a link: the name of a top-level declaration, with
/// its package where the link spells one.
pub(super) type LinkEdit = (FileId, TextRange, String);

impl<'db> Plan<'_, 'db> {
    /// The links that the move changes, where `added` holds the imports each
    /// file gains.
    pub(super) fn moved_links(&self, added: &Added) -> Vec<LinkEdit> {
        let db = self.db;
        let mut moved: FxHashMap<(SmolStr, SmolStr), Target> = FxHashMap::default();
        for name in &self.names {
            moved.insert(
                (name.old_package.clone(), name.old.clone()),
                Target {
                    package: name.new_package.clone(),
                    name: name.new.clone(),
                },
            );
        }
        let packages: FxHashSet<&SmolStr> = self.old_packages.values().collect();
        let any = spelling_any(&packages);
        let mut edits = Vec::new();
        for &id in &self.files {
            let Some(source) = db.lookup_file(id) else {
                continue;
            };
            let content = source.content(db);
            // A link reaches a moved declaration, or one that a moved file
            // leaves, from its package, or through an import or a name that
            // spells the package. The word filter holds no words of comments.
            let reaches = packages.contains(&super::package_of(db, source))
                || any.as_ref().is_none_or(|any| any.is_match(content));
            if !reaches || !(content.contains("/**") || content.contains("///")) {
                continue;
            }
            db.unwind_if_revision_cancelled();
            let index = crate::references::file_references(db, source);
            let mut scope = None;
            for (symbol, ranges) in index.documentation() {
                let Some((package, name)) = self.top_level_of(source, symbol) else {
                    continue;
                };
                let stays = Target {
                    package: package.clone(),
                    name: name.clone(),
                };
                let target = moved
                    .get(&(package.clone(), name.clone()))
                    .unwrap_or(&stays);
                for &range in ranges {
                    let Some(head) = head(&content[range], &package, &name) else {
                        continue;
                    };
                    let scope = scope.get_or_insert_with(|| Scope::of(self, id, source, added));
                    let old = &content[range][..head.end];
                    let Some(new) = scope.spelled(&package, &name, target, head.qualified) else {
                        continue;
                    };
                    if new != old {
                        let range = TextRange::at(range.start(), TextSize::of(old));
                        edits.push((physical_file(db, id), range, new));
                    }
                }
            }
        }
        edits.sort_by_key(|(id, range, _)| (*id, range.start()));
        edits.dedup();
        edits
    }

    /// The package and the name of the top-level declaration that `symbol`
    /// is or is in.
    fn top_level_of(
        &self,
        source: SourceFile,
        symbol: &DefKind<'db>,
    ) -> Option<(SmolStr, SmolStr)> {
        let db = self.db;
        let view = symbol_view(db, source);
        if let DefKind::TypeAlias(alias) = symbol {
            let (file, item) = vlie_declarations_kotlin::source_alias_item(db, *alias)?;
            let package = super::package_of(db, db.lookup_file(file)?);
            return Some((package, item.name.as_str().into()));
        }
        let owner = vlie_analysis_symbols::symbol::owner_of(symbol)?;
        if !matches!(owner.origin(db), DeclOrigin::Source(_)) {
            return None;
        }
        let fqn = owner.fqn(db);
        // Kotlin names a function of a file by itself, without the facade.
        let name = if !matches!(symbol, DefKind::Type(_))
            && type_decl(db, view, owner).is_kotlin_file_facade(db)
        {
            crate::navigation::def_name(db, view, symbol)?
        } else {
            fqn.class_path.first()?.clone()
        };
        Some((fqn.package, name))
    }
}

/// What matches a text that spells one of `packages`, in Java or in Kotlin;
/// `None` when one pattern can't hold them all.
fn spelling_any(packages: &FxHashSet<&SmolStr>) -> Option<regex::Regex> {
    let mut names: Vec<String> = packages
        .iter()
        .filter(|package| !package.is_empty())
        .flat_map(|package| {
            let kotlin = crate::rename::kotlin_path(package);
            [regex::escape(package), regex::escape(&kotlin)]
        })
        .collect();
    names.sort_unstable();
    names.dedup();
    // No alternative at all matches nothing.
    let pattern = if names.is_empty() {
        "[a&&b]".to_owned()
    } else {
        names.join("|")
    };
    regex::Regex::new(&pattern).ok()
}

/// The start of a link that names a top-level declaration.
struct Head {
    /// Where the name of the declaration ends.
    end: usize,
    /// Whether the package is before it.
    qualified: bool,
}

/// The part of the link `text` that names the top-level declaration `name`
/// of `package`; `None` for a link that starts elsewhere, as `#f` does.
fn head(text: &str, package: &str, name: &str) -> Option<Head> {
    let ends = |end: usize| {
        !text[end..].starts_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '`'))
    };
    let names = [name.to_owned(), format!("`{name}`")];
    let simple = |from: usize| {
        names
            .iter()
            .find(|name| text[from..].starts_with(name.as_str()) && ends(from + name.len()))
            .map(|name| from + name.len())
    };
    if let Some(end) = simple(0) {
        return Some(Head {
            end,
            qualified: false,
        });
    }
    if package.is_empty() {
        return None;
    }
    [Cow::Borrowed(package), crate::rename::kotlin_path(package)]
        .iter()
        .find_map(|package| {
            let dot = text.strip_prefix(package.as_ref())?.starts_with('.');
            let end = simple(package.len() + 1).filter(|_| dot)?;
            Some(Head {
                end,
                qualified: true,
            })
        })
}

/// What a file's simple names mean after the move.
struct Scope {
    language: vlie_core::Language,
    lands: SmolStr,
    /// The paths of the imports without an alias, as they are written now.
    imports: Vec<SmolStr>,
    /// The paths of the imports the move adds.
    added: Vec<SmolStr>,
}

impl Scope {
    fn of(plan: &Plan<'_, '_>, id: FileId, source: SourceFile, added: &Added) -> Self {
        let db = plan.db;
        Self {
            language: source.language(db),
            lands: plan.lands(id, source),
            imports: ImportBlock::of(db, source)
                .imports()
                .iter()
                .filter(|import| import.alias.is_none())
                .map(|import| import.path.clone())
                .collect(),
            added: added
                .get(&physical_file(db, id))
                .cloned()
                .unwrap_or_default(),
        }
    }

    /// How a link of the file names `target`, which was `name` of `package`.
    /// `None` where no link can: Java names nothing of the default package
    /// from another one.
    fn spelled(
        &self,
        package: &str,
        name: &str,
        target: &Target,
        was_qualified: bool,
    ) -> Option<String> {
        let language = self.language;
        let path = qualified(language, &target.package, &target.name);
        let simple = qualified(language, "", &target.name);
        let imports = |path: &str| self.imports.iter().any(|import| import == path);
        let on_demand = |package: &str| {
            !package.is_empty() && imports(&format!("{}.*", spelled(language, package)))
        };
        let in_scope = self.lands == target.package
            || imports(&qualified(language, package, name))
            || self.added.contains(&path)
            || on_demand(&target.package);
        if was_qualified && !target.package.is_empty() || !was_qualified && !in_scope {
            return (!target.package.is_empty()).then(|| path.to_string());
        }
        (in_scope || language.is_kotlin()).then(|| simple.to_string())
    }
}
