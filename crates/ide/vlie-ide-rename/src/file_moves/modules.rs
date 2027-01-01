// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `exports` and `opens` of a module declaration after a move. A package
//! that nothing is left in can't be exported (JLS 7.7.2), so what the
//! directive says goes to the packages its files move to. The classes that
//! `uses` and `provides` name are references, which the plan follows as in
//! any other file.

use rowan::TextRange;
use rustc_hash::{FxHashMap, FxHashSet};
use salsa::Database as _;
use smol_str::SmolStr;
use vlie_core::FileId;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::SourceFile;
use vlie_syntax_kind::SyntaxKind;

use super::packages::{Plan, checked_package};
use super::{PhysicalEdits, physical_file};
use crate::rename::RenameError;

const IN_UNNAMED_PACKAGE: RenameError = RenameError::NotRenamable {
    reason: "a file of a named module that would then be in the default package",
};

const EXPORTED_TO_FEWER: RenameError = RenameError::NotRenamable {
    reason: "a package into one that the module exports or opens to other modules",
};

/// An `exports` or `opens` directive.
struct Directive {
    /// The directive, from its keyword to its semicolon.
    range: TextRange,
    keyword: SmolStr,
    package: SmolStr,
    package_range: TextRange,
    /// The modules it is limited to, sorted; empty for all of them.
    targets: Vec<SmolStr>,
}

impl Directive {
    fn of(root: &SyntaxNode, node: &SyntaxNode) -> Option<Self> {
        let (keyword, names) = crate::navigation::directive_names(node);
        let keyword = keyword.filter(|word| matches!(word.as_str(), "exports" | "opens"))?;
        let dotted = |name: &[vlie_parse_queries::SyntaxToken]| -> SmolStr {
            let segments: Vec<&str> = name.iter().map(|segment| segment.text()).collect();
            segments.join(".").into()
        };
        let (package, targets) = names.split_first()?;
        let mut targets: Vec<SmolStr> = targets.iter().map(|name| dotted(name)).collect();
        targets.sort_unstable();
        Some(Self {
            range: vlie_parse_queries::positioning::significant_range(root, node.text_range()),
            keyword,
            package: dotted(package),
            package_range: package
                .first()?
                .text_range()
                .cover(package.last()?.text_range()),
            targets,
        })
    }

    /// Whether the modules this directive names have what `other` gives its
    /// own.
    fn covers(&self, other: &Self) -> bool {
        self.targets.is_empty()
            || !other.targets.is_empty()
                && other
                    .targets
                    .iter()
                    .all(|target| self.targets.binary_search(target).is_ok())
    }
}

impl Plan<'_, '_> {
    /// Rewrite the `exports` and `opens` of each module declaration that a
    /// moved file is compiled with.
    pub(super) fn move_module_packages(
        &self,
        edits: &mut PhysicalEdits,
    ) -> Result<(), RenameError> {
        let db = self.db;
        for &id in &self.files {
            let Some(source) = db.lookup_file(id).filter(|_| physical_file(db, id) == id) else {
                continue;
            };
            let declares_module = vlie_item_tree::queries::item_tree(db, source)
                .items
                .iter()
                .any(|item| matches!(item, vlie_item_tree::Item::Module(_)));
            if declares_module {
                db.unwind_if_revision_cancelled();
                let changed = self.moved_directives(id, source)?;
                if !changed.is_empty() {
                    edits.entry(id).or_default().extend(changed);
                }
            }
        }
        Ok(())
    }

    /// The packages that the module declaration `module` is left without a
    /// file in, each with the packages its files move to.
    fn emptied_in_module(
        &self,
        module: FileId,
    ) -> Result<FxHashMap<SmolStr, Vec<SmolStr>>, RenameError> {
        let db = self.db;
        let mut emptied: FxHashMap<SmolStr, Vec<SmolStr>> = FxHashMap::default();
        let compiled: Vec<(FileId, SourceFile)> = self
            .files
            .iter()
            .filter(|&&file| {
                file != module && vlie_declaration_index::compilation_sees(db, module, file)
            })
            .filter_map(|&file| Some((file, db.lookup_file(file)?)))
            .collect();
        let mut seen = FxHashSet::default();
        for &(file, source) in &compiled {
            let Some(old) = self.old_packages.get(&file) else {
                continue;
            };
            let lands = self.lands(file, source);
            if lands.is_empty() {
                return Err(IN_UNNAMED_PACKAGE);
            }
            if seen.insert((old.clone(), lands.clone())) {
                emptied.entry(old.clone()).or_default().push(lands);
            }
        }
        if !emptied.is_empty() {
            for &(file, source) in &compiled {
                emptied.remove(&self.lands(file, source));
            }
        }
        Ok(emptied)
    }

    fn moved_directives(
        &self,
        module: FileId,
        source: SourceFile,
    ) -> Result<Vec<(TextRange, String)>, RenameError> {
        let db = self.db;
        let emptied = self.emptied_in_module(module)?;
        if emptied.is_empty() {
            return Ok(Vec::new());
        }
        let content = source.content(db);
        let root = vlie_parse_queries::queries::full_cst(db, source).cst();
        let (moved, mut kept): (Vec<Directive>, Vec<Directive>) = root
            .descendants()
            .filter(|node| node.kind() == SyntaxKind::MODULE_DIRECTIVE)
            .filter_map(|node| Directive::of(&root, &node))
            .partition(|directive| emptied.contains_key(&directive.package));
        let mut changes = Vec::new();
        for directive in moved {
            let line = line_start(content, directive.range);
            let mut written: Vec<String> = Vec::new();
            for package in &emptied[&directive.package] {
                let same = kept
                    .iter()
                    .find(|d| d.keyword == directive.keyword && d.package == *package);
                if let Some(same) = same {
                    if same.covers(&directive) {
                        continue;
                    }
                    return Err(EXPORTED_TO_FEWER);
                }
                let spelled = checked_package(db, module, &self.destinations, package)?;
                let head = TextRange::new(directive.range.start(), directive.package_range.start());
                let tail = TextRange::new(directive.package_range.end(), directive.range.end());
                written.push(format!(
                    "{}{}{}",
                    &content[head],
                    spelled.spelling(),
                    &content[tail]
                ));
                kept.push(Directive {
                    package: package.clone(),
                    keyword: directive.keyword.clone(),
                    targets: directive.targets.clone(),
                    ..directive
                });
            }
            if written.is_empty() {
                // The directive goes with the line break before it.
                let range = TextRange::new(line.start(), directive.range.end());
                changes.push((range, String::new()));
            } else {
                changes.push((directive.range, written.join(&content[line])));
            }
        }
        Ok(changes)
    }
}

/// The line break and the indentation before `range`, empty where something
/// else is before it on its line.
fn line_start(content: &str, range: TextRange) -> TextRange {
    let before = &content[..usize::from(range.start())];
    let line = before.trim_end_matches([' ', '\t']);
    let start = line.strip_suffix('\n').map_or(before.len(), |rest| {
        rest.strip_suffix('\r').unwrap_or(rest).len()
    });
    TextRange::new(rowan::TextSize::of(&before[..start]), range.start())
}
