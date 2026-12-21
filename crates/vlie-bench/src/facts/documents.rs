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
pub(crate) struct Fold {
    /// The first line a range may start on.
    pub(crate) first: u32,
    /// The last line a range may start on: the `{`'s.
    pub(crate) last: u32,
}

/// A `var` declaration, which an inlay-hint answer must label with its type.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct VarHint {
    /// The line of the variable's name.
    pub(crate) line: u32,
    /// The simple name of the type javac inferred, without type arguments.
    pub(crate) type_name: String,
}

/// A file and what a request on it expects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileExpectation<T> {
    /// The absolute path.
    pub(crate) file: PathBuf,
    /// What a correct server answers for it.
    pub(crate) expected: T,
}

/// The simple name of a type as javac prints it, without type arguments or
/// array brackets: `java.util.List<java.lang.String>` gives `List`, and an
/// anonymous class's `<anonymous java.lang.Runnable>` gives `Runnable`.
pub(crate) fn simple_type_name(text: &str) -> String {
    let text = text.strip_prefix("<anonymous ").unwrap_or(text);
    let end = text.find(['<', '[', '&', '>', ' ']).unwrap_or(text.len());
    let head = &text[..end];
    head.rsplit('.').next().unwrap_or(head).to_string()
}

impl Facts {
    /// The folds `file` must have: each pair of braces whose `}` is at least
    /// two lines below its `{`, so a fold of the lines between is non-empty.
    pub(crate) fn folds(&self, file: &Path) -> Vec<Fold> {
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
    pub(crate) fn link_files(&self, count: usize) -> Vec<FileExpectation<Vec<String>>> {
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
    pub(crate) fn var_files(&self, count: usize) -> Vec<FileExpectation<Vec<VarHint>>> {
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
    /// annotated with one of [`TEST_ANNOTATIONS`].
    pub(crate) fn test_files(&self, count: usize) -> Vec<FileExpectation<usize>> {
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
    pub(crate) fn inline_value_names(&self, site: &Site, lines: Range<u32>) -> Vec<String> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::positions::{Location, Target};
    use crate::facts::schema::{Pos, Span};

    /// `m(int p)` declares `x` on line 2, `inner` in an `if` block on lines
    /// 3 to 6, an implicit lambda parameter `e` on line 7 and `y` on line 8,
    /// and stops on line 9, where `x` is used.
    const STOPPED: &str = r#"{"k":"decl","file":"A.java","kind":"method","name":"m","owner":"p.A","sym":"p.A#m(int)","name_range":[1,9,1,10],"range":[1,4,12,5],"access":"package","static":false,"top":false,"type":"void"}
{"k":"block","file":"A.java","kind":"method","range":[1,30,12,5],"head":[1,4]}
{"k":"block","file":"A.java","kind":"block","range":[3,20,6,9],"head":[3,8]}
{"k":"decl","file":"A.java","kind":"param","name":"p","owner":"p.A#m(int)","sym":"local:A.java:1:15","name_range":[1,15,1,16],"range":[1,11,1,16],"access":"package","static":false,"top":false,"type":"int"}
{"k":"decl","file":"A.java","kind":"local","name":"x","owner":"p.A#m(int)","sym":"local:A.java:2:12","name_range":[2,12,2,13],"range":[2,8,2,18],"access":"package","static":false,"top":false,"type":"int"}
{"k":"decl","file":"A.java","kind":"local","name":"inner","owner":"p.A#m(int)","sym":"local:A.java:4:16","name_range":[4,16,4,21],"range":[4,12,4,26],"access":"package","static":false,"top":false,"type":"int"}
{"k":"decl","file":"A.java","kind":"lambda_param","name":"e","owner":"p.A#m(int)","sym":"local:A.java:7:20","name_range":[7,20,7,21],"range":[7,20,7,21],"access":"package","static":false,"top":false,"type":"int"}
{"k":"decl","file":"A.java","kind":"local","name":"y","owner":"p.A#m(int)","sym":"local:A.java:8:12","name_range":[8,12,8,13],"range":[8,8,8,18],"access":"package","static":false,"top":false,"type":"int"}
{"k":"ref","file":"A.java","range":[5,12,5,17],"name":"inner","sym":"local:A.java:4:16","target_kind":"local","origin":"source","target_file":"A.java","qualified":false,"ctx":"other"}
{"k":"ref","file":"A.java","range":[5,20,5,21],"name":"x","sym":"local:A.java:2:12","target_kind":"local","origin":"source","target_file":"A.java","qualified":false,"ctx":"other"}
{"k":"ref","file":"A.java","range":[7,25,7,26],"name":"e","sym":"local:A.java:7:20","target_kind":"local","origin":"source","target_file":"A.java","qualified":false,"ctx":"other"}
{"k":"ref","file":"A.java","range":[7,29,7,30],"name":"p","sym":"local:A.java:1:15","target_kind":"local","origin":"source","target_file":"A.java","qualified":false,"ctx":"other"}
{"k":"ref","file":"A.java","range":[9,8,9,9],"name":"x","sym":"local:A.java:2:12","target_kind":"local","origin":"source","target_file":"A.java","qualified":false,"ctx":"other"}
{"k":"ref","file":"A.java","range":[9,12,9,13],"name":"y","sym":"local:A.java:8:12","target_kind":"local","origin":"source","target_file":"A.java","qualified":false,"ctx":"other"}
{"k":"ref","file":"A.java","range":[10,8,10,9],"name":"y","sym":"local:A.java:8:12","target_kind":"local","origin":"source","target_file":"A.java","qualified":false,"ctx":"other"}
{"k":"summary","project":"p","jdk":"25","files":1,"errors":0,"unresolved":0,"max_unresolved":0}"#;

    /// REQ-4006, REQ-9853: stopped on one line, an inline-value request
    /// expects the method's locals and parameters referenced up to that
    /// line, declared before it and in scope there: not `inner`, whose block
    /// has closed, nor the lambda's `e`, nor what is used after the stop.
    #[test]
    fn inline_values_expect_the_names_visible_at_the_stop() {
        let facts = Facts::parse(Path::new("/p"), STOPPED).unwrap();
        let x = Location {
            file: PathBuf::from("/p/A.java"),
            range: Span(2, 12, 2, 13),
        };
        let site = Site {
            file: PathBuf::from("/p/A.java"),
            position: Pos(9, 8),
            expected: Expected::Target(Target {
                name: "x".into(),
                location: Some(x.clone()),
                class_name: None,
                type_text: Some("int".into()),
                occurrences: vec![x],
            }),
        };
        assert_eq!(facts.inline_value_names(&site, 0..15), ["p", "x", "y"]);
        assert_eq!(facts.inline_value_names(&site, 9..15), ["x", "y"]);
    }

    #[test]
    fn a_type_prints_by_its_simple_name_without_arguments() {
        assert_eq!(
            simple_type_name("java.util.ArrayList<shapes.Shape>"),
            "ArrayList"
        );
        assert_eq!(simple_type_name("int[]"), "int");
        assert_eq!(
            simple_type_name("<anonymous java.lang.Runnable>"),
            "Runnable"
        );
        assert_eq!(simple_type_name("double"), "double");
    }
}
