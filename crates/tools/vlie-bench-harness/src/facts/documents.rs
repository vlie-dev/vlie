// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a whole-document or range request expects of one file: the folds a
//! folding-range answer starts (K1), the links in its comments (K4), a hint at
//! each `var` declaration (L1), its test methods (L3), and the locals an
//! inline-value request expects in a range (L5).

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use super::Facts;
use super::check::type_tokens;
use super::positions::{Expected, LOCAL_KINDS, Site, spread};
use super::schema::{Block, Decl, Pos};

/// The annotations that mark a test method, by binary name (L3).
const TEST_ANNOTATIONS: &[&str] = &[
    "org.junit.Test",
    "org.junit.jupiter.api.Test",
    "org.junit.jupiter.api.RepeatedTest",
    "org.junit.jupiter.params.ParameterizedTest",
    "org.testng.annotations.Test",
];

/// A multi-line type body, method body or block, which a folding-range answer
/// must start a range for on a line from `first` to `last`: from the line its
/// construct starts on, modifiers and annotations included, to the line of its
/// `{`, since servers differ in which of those lines a fold starts on.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Fold {
    /// The first line a range may start on.
    pub first: u32,
    /// The last line a range may start on: the `{`'s.
    pub last: u32,
}

/// A `var` declaration, which an inlay-hint answer must label with its type.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VarHint {
    /// The line of the variable's name.
    pub line: u32,
    /// The simple name of the type javac inferred, without type arguments.
    pub type_name: String,
}

/// A file and what a request on it expects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileExpectation<T> {
    /// The absolute path.
    pub file: PathBuf,
    /// What a correct server answers for it.
    pub expected: T,
}

/// The simple name of a type as javac prints it, without qualifiers,
/// annotations, type arguments or array brackets:
/// `java.util.List<java.lang.String>` gives `List`,
/// `p.Outer<java.lang.String>.Inner` gives `Inner`, and an anonymous class's
/// `<anonymous java.lang.Runnable>` gives `Runnable`.
pub fn simple_type_name(text: &str) -> String {
    let text = text.strip_prefix("<anonymous ").unwrap_or(text);
    let mut name = String::new();
    let mut depth = 0u32;
    for token in type_tokens(text) {
        match token.as_str() {
            "<" => depth += 1,
            ">" => depth = depth.saturating_sub(1),
            "[" | "&" if depth == 0 => break,
            _ if depth == 0 => name = token,
            _ => {}
        }
    }
    name
}

impl Facts {
    /// The folds `file` must have: each pair of braces whose `}` is at least
    /// two lines below its `{`, so a fold of the lines between is non-empty.
    pub fn folds(&self, file: &Path) -> Vec<Fold> {
        let file = self.relative(file);
        let folds: BTreeSet<Fold> = self
            .blocks
            .iter()
            .filter(|b| b.file == file && b.range.2 >= b.range.0 + 2)
            .map(|b| Fold {
                first: b.head.line(),
                last: b.range.0,
            })
            .collect();
        folds.into_iter().collect()
    }

    /// Up to `count` files whose comments hold URLs, by the position rule over
    /// the files in path order, each with every URL in its comments; when no
    /// comment holds one, the rule's spread of every file, each expecting none.
    pub fn link_files(&self, count: usize) -> Vec<FileExpectation<Vec<String>>> {
        let mut by_file: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for c in self.comments.iter().filter(|c| !c.urls.is_empty()) {
            by_file
                .entry(c.file.as_str())
                .or_default()
                .extend(c.urls.iter().cloned());
        }
        if by_file.is_empty() {
            by_file = self
                .files
                .iter()
                .map(|f| (f.file.as_str(), Vec::new()))
                .collect();
        }
        self.spread_files(by_file, count)
    }

    /// Up to `count` files that declare a local with `var`, by the position
    /// rule over the files in path order, each with its `var` declarations.
    pub fn var_files(&self, count: usize) -> Vec<FileExpectation<Vec<VarHint>>> {
        let mut by_file: BTreeMap<&str, Vec<VarHint>> = BTreeMap::new();
        for d in self.decls.iter().filter(|d| d.is_var && d.kind == "local") {
            let Some(type_text) = &d.type_text else {
                continue;
            };
            by_file.entry(d.file.as_str()).or_default().push(VarHint {
                line: d.name_range.0,
                type_name: simple_type_name(type_text),
            });
        }
        self.spread_files(by_file, count)
    }

    /// Up to `count` files that declare test methods, by the position rule
    /// over the files in path order, each with the number of its methods
    /// annotated with one of `TEST_ANNOTATIONS`.
    pub fn test_files(&self, count: usize) -> Vec<FileExpectation<usize>> {
        let mut by_file: BTreeMap<&str, usize> = BTreeMap::new();
        for d in self.decls.iter().filter(|d| {
            d.kind == "method"
                && d.annotations
                    .iter()
                    .any(|a| TEST_ANNOTATIONS.contains(&a.as_str()))
        }) {
            *by_file.entry(d.file.as_str()).or_default() += 1;
        }
        self.spread_files(by_file, count)
    }

    /// The position rule's spread of `by_file`, whose keys are relative paths.
    fn spread_files<T: Clone>(
        &self,
        by_file: BTreeMap<&str, T>,
        count: usize,
    ) -> Vec<FileExpectation<T>> {
        let all: Vec<(&str, T)> = by_file.into_iter().collect();
        spread(all.len(), count)
            .into_iter()
            .map(|i| FileExpectation {
                file: self.absolute(all[i].0),
                expected: all[i].1.clone(),
            })
            .collect()
    }

    /// The names an inline-value request for `lines` of `site`'s file expects,
    /// stopped on `site`'s line (REQ-4006, REQ-9853): the locals and
    /// parameters of the method declaring `site`'s local that are used on
    /// those lines up to the stop, declared before the stop's line and in
    /// scope there, sorted.
    ///
    /// A local's scope is read from the braces around it, from the start of
    /// their construct, so a `for` variable's ends with its loop's block. A
    /// lambda's implicit parameter, or a parameter inside a body with no
    /// braces of its own, has no braces to bound it and is never expected.
    pub fn inline_value_names(&self, site: &Site, lines: Range<u32>) -> Vec<String> {
        let Expected::Target(target) = &site.expected else {
            return Vec::new();
        };
        let Some(location) = &target.location else {
            return Vec::new();
        };
        let file = self.relative(&site.file);
        let decls = self.decl_index();
        let Some(owner) = self
            .decls
            .iter()
            .find(|d| d.file == file && d.name_range == location.range)
            .map(|d| d.owner.as_str())
        else {
            return Vec::new();
        };
        let stop = site.position.line();
        let blocks: Vec<&Block> = self.blocks.iter().filter(|b| b.file == file).collect();
        let names: BTreeSet<&str> = self
            .refs
            .iter()
            .filter(|r| {
                r.file == file
                    && lines.contains(&r.range.0)
                    && r.range.0 <= stop
                    && LOCAL_KINDS.contains(&r.target_kind.as_str())
            })
            .filter(|r| {
                r.target_file
                    .as_deref()
                    .and_then(|f| decls.get(&(f, r.sym.as_str())))
                    .is_some_and(|d| d.owner == owner && visible_at(d, &blocks, stop))
            })
            .map(|r| r.name.as_str())
            .collect();
        names.into_iter().map(str::to_string).collect()
    }
}

/// Whether the local or parameter `decl` is declared before line `stop` and
/// in scope on it, as the braces of `blocks` bound it.
fn visible_at(decl: &Decl, blocks: &[&Block], stop: u32) -> bool {
    let name = decl.name_range.start();
    let stop = Pos(stop, 0);
    if name >= stop || decl.kind == "lambda_param" {
        return false;
    }
    // The braces whose construct, from its start to the closing brace,
    // holds the name most closely.
    let innermost = blocks
        .iter()
        .filter(|b| b.head <= name && name < b.range.end())
        .max_by_key(|b| (b.head, std::cmp::Reverse(b.range.end())));
    let Some(block) = innermost else {
        return true;
    };
    // A parameter written inside the braces belongs to a lambda with no
    // braces of its own.
    if decl.kind == "param" && name >= block.range.start() {
        return false;
    }
    block.head <= stop && stop < block.range.end()
}
