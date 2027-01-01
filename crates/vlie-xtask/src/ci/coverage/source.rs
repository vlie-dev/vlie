// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the sources say about the coverage: which code isn't counted, because
//! the list of the repository or the code itself says that it is no part of the
//! product.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use proc_macro2::Span;
use regex::Regex;
use serde::Deserialize;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Attribute, Expr, ExprLit, Lit, Meta, Token};

use super::model::Files;

/// The list of what is left out, from the root of the repository.
pub(super) const EXCLUSIONS: &str = ".config/coverage.toml";

#[derive(Deserialize)]
struct List {
    exclude: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    path: String,
    reason: String,
}

/// What of a workspace is counted.
#[derive(Default)]
pub(super) struct Counted {
    excluded: Vec<Regex>,
    /// Files of modules that only a test build compiles.
    test_files: BTreeSet<String>,
    /// The lines of items that only a test build compiles, by file.
    test_lines: BTreeMap<String, Vec<RangeInclusive<u32>>>,
    /// Files with a function of the product.
    code: BTreeSet<String>,
}

impl Counted {
    /// Reads the list and the modules of the crates in the folders `crates`,
    /// each from the root of the repository and empty for the root crate.
    pub(super) fn read(root: &Path, crates: &[&str]) -> Result<Self> {
        let path = root.join(EXCLUSIONS);
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let list: List = toml::from_str(&text).with_context(|| format!("parsing {EXCLUSIONS}"))?;
        let mut counted = Self::default();
        for entry in list.exclude {
            ensure!(
                !entry.reason.trim().is_empty(),
                "{EXCLUSIONS}: {} has no reason",
                entry.path
            );
            counted.excluded.push(Regex::new(&entry.path)?);
        }
        for dir in crates {
            let source = Path::new(dir).join("src");
            let mut crate_roots = vec![source.join("lib.rs"), source.join("main.rs")];
            if let Ok(entries) = std::fs::read_dir(root.join(&source).join("bin")) {
                for entry in entries {
                    let path = entry?.path();
                    if path.extension().is_some_and(|extension| extension == "rs") {
                        crate_roots.push(path.strip_prefix(root)?.to_owned());
                    }
                }
            }
            for file in crate_roots {
                if root.join(&file).is_file() {
                    let children = file.parent().map(Path::to_owned).unwrap_or_default();
                    counted.module(root, &file, children, false)?;
                }
            }
        }
        Ok(counted)
    }

    /// Reads the module in `file`, whose own modules are in `children`.
    fn module(&mut self, root: &Path, file: &Path, children: PathBuf, test: bool) -> Result<()> {
        let name = slashed(file);
        let text = std::fs::read_to_string(root.join(file))
            .with_context(|| format!("reading {name}"))?;
        let syntax = syn::parse_file(&text).with_context(|| format!("parsing {name}"))?;
        let test = test || syntax.attrs.iter().any(is_test_only);
        let mut items = Items {
            outer: file.parent().map(Path::to_owned).unwrap_or_default(),
            children,
            inline: 0,
            test,
            test_lines: Vec::new(),
            has_code: false,
            modules: Vec::new(),
        };
        items.visit_file(&syntax);
        if test {
            self.test_files.insert(name);
        } else {
            if items.has_code {
                self.code.insert(name.clone());
            }
            self.test_lines.insert(name, items.test_lines);
        }
        for module in items.modules {
            if root.join(&module.file).is_file() {
                self.module(root, &module.file, module.children, module.test)?;
            }
        }
        Ok(())
    }

    fn excluded(&self, path: &str) -> bool {
        self.test_files.contains(path) || self.excluded.iter().any(|entry| entry.is_match(path))
    }

    /// Whether a file below `prefix` has a function that is counted.
    pub(super) fn has_code(&self, prefix: &str) -> bool {
        self.code
            .iter()
            .any(|file| file.starts_with(prefix) && !self.excluded(file))
    }

    /// Leaves in `files` only what is counted.
    pub(super) fn filter(&self, files: &mut Files) {
        files.retain(|path, coverage| {
            if self.excluded(path) {
                return false;
            }
            if let Some(ranges) = self.test_lines.get(path) {
                let kept = |line: u32| !ranges.iter().any(|range| range.contains(&line));
                let lines = &mut coverage.lines;
                lines.all.retain(|&line| kept(line));
                lines.hit.retain(|&line| kept(line));
                let regions = &mut coverage.regions;
                regions.all.retain(|region| kept(region[0]));
                regions.hit.retain(|region| kept(region[0]));
                let functions = &mut coverage.functions;
                functions.all.retain(|start| kept(start[0]));
                functions.hit.retain(|start| kept(start[0]));
            }
            !coverage.lines.all.is_empty() || !coverage.functions.all.is_empty()
        });
    }
}

fn slashed(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// A module in a file of its own.
struct Module {
    file: PathBuf,
    children: PathBuf,
    test: bool,
}

/// Walks the items of one file.
struct Items {
    /// The folder that a `#[path]` outside an inline module starts from.
    outer: PathBuf,
    /// The folder of the modules declared here.
    children: PathBuf,
    /// How many inline modules are around.
    inline: usize,
    test: bool,
    test_lines: Vec<RangeInclusive<u32>>,
    has_code: bool,
    modules: Vec<Module>,
}

impl Items {
    /// Records an item with `attributes` that spans `span`, and returns
    /// whether only a test build compiles it.
    fn enter(&mut self, attributes: &[Attribute], span: Span) -> bool {
        let test = attributes.iter().any(is_test_only);
        if test && !self.test {
            let line = |line: usize| u32::try_from(line).unwrap_or(u32::MAX);
            let start = attributes
                .iter()
                .map(|attribute| attribute.span().start().line)
                .chain([span.start().line])
                .min()
                .unwrap_or_default();
            self.test_lines.push(line(start)..=line(span.end().line));
        }
        test || self.test
    }

    fn module(&mut self, module: &syn::ItemMod, test: bool) {
        let name = module.ident.to_string();
        let name = name.trim_start_matches("r#");
        let named = module.attrs.iter().find_map(path_attribute);
        let (file, children) = match named {
            Some(path) => {
                let base = if self.inline == 0 {
                    &self.outer
                } else {
                    &self.children
                };
                let file = normalized(&base.join(path));
                // A file named by `#[path]` owns its folder, as `mod.rs` does.
                let children = file.parent().map(Path::to_owned).unwrap_or_default();
                (file, children)
            }
            None => {
                let flat = self.children.join(format!("{name}.rs"));
                let file = if flat.is_file() || !self.children.join(name).join("mod.rs").is_file() {
                    flat
                } else {
                    self.children.join(name).join("mod.rs")
                };
                (file, self.children.join(name))
            }
        };
        self.modules.push(Module {
            file,
            children,
            test,
        });
    }
}

impl<'ast> Visit<'ast> for Items {
    fn visit_item_mod(&mut self, module: &'ast syn::ItemMod) {
        let test = self.enter(&module.attrs, module.span());
        if module.content.is_none() {
            self.module(module, test);
            return;
        }
        let outer = std::mem::replace(&mut self.test, test);
        let children = self.children.clone();
        self.children.push(module.ident.to_string());
        self.inline += 1;
        visit::visit_item_mod(self, module);
        self.inline -= 1;
        self.children = children;
        self.test = outer;
    }

    fn visit_item_fn(&mut self, function: &'ast syn::ItemFn) {
        if !self.enter(&function.attrs, function.span()) {
            self.has_code = true;
            visit::visit_item_fn(self, function);
        }
    }

    fn visit_impl_item_fn(&mut self, function: &'ast syn::ImplItemFn) {
        if !self.enter(&function.attrs, function.span()) {
            self.has_code = true;
            visit::visit_impl_item_fn(self, function);
        }
    }

    fn visit_item_impl(&mut self, block: &'ast syn::ItemImpl) {
        if !self.enter(&block.attrs, block.span()) {
            visit::visit_item_impl(self, block);
        }
    }

    fn visit_item_use(&mut self, import: &'ast syn::ItemUse) {
        self.enter(&import.attrs, import.span());
    }

    fn visit_item_static(&mut self, item: &'ast syn::ItemStatic) {
        self.enter(&item.attrs, item.span());
    }

    fn visit_item_const(&mut self, item: &'ast syn::ItemConst) {
        self.enter(&item.attrs, item.span());
    }

    fn visit_item_macro(&mut self, item: &'ast syn::ItemMacro) {
        self.enter(&item.attrs, item.span());
    }
}

/// `a/b/../c` as `a/c`.
fn normalized(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        if component == std::path::Component::ParentDir {
            result.pop();
        } else if component != std::path::Component::CurDir {
            result.push(component);
        }
    }
    result
}

fn path_attribute(attribute: &Attribute) -> Option<String> {
    let Meta::NameValue(pair) = &attribute.meta else {
        return None;
    };
    match &pair.value {
        Expr::Lit(ExprLit {
            lit: Lit::Str(path),
            ..
        }) if pair.path.is_ident("path") => Some(path.value()),
        _ => None,
    }
}

/// `#[test]`, a test attribute of a library such as `#[tokio::test]`, or a
/// `cfg` that holds only in a test build.
fn is_test_only(attribute: &Attribute) -> bool {
    let path = attribute.path();
    if path.segments.last().is_some_and(|last| last.ident == "test") {
        return true;
    }
    path.is_ident("cfg")
        && attribute
            .parse_args::<Meta>()
            .is_ok_and(|condition| needs_test(&condition))
}

/// Whether the `cfg` condition can't hold without `test`.
fn needs_test(condition: &Meta) -> bool {
    match condition {
        Meta::Path(path) => path.is_ident("test"),
        Meta::List(list) => {
            let parts = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated);
            let Ok(parts) = parts else {
                return false;
            };
            if list.path.is_ident("all") {
                parts.iter().any(needs_test)
            } else {
                list.path.is_ident("any") && !parts.is_empty() && parts.iter().all(needs_test)
            }
        }
        Meta::NameValue(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, path: &str, text: &str) {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
        std::fs::write(path, text).expect("a file");
    }

    fn files(paths: &[&str], lines: &[u32]) -> Files {
        paths
            .iter()
            .map(|path| {
                let mut coverage = super::super::model::FileCoverage::default();
                for &line in lines {
                    coverage.lines.add(line, true);
                }
                ((*path).to_owned(), coverage)
            })
            .collect()
    }

    #[test]
    fn test_code_and_listed_files_are_not_counted() {
        let checkout = tempfile::tempdir().expect("a folder");
        let root = checkout.path();
        write(
            root,
            EXCLUSIONS,
            "[[exclude]]\npath = '/generated\\.rs$'\nreason = \"generated\"\n",
        );
        write(
            root,
            "crates/a/src/lib.rs",
            "mod generated;\nmod model;\nfn product() {}\n\
             #[cfg(test)]\nmod tests {\n    fn helper() {}\n}\n\
             #[cfg(all(test, unix))]\n#[path = \"elsewhere.rs\"]\nmod more;\n\
             #[cfg(any(test, windows))]\nfn both() {}\n",
        );
        write(root, "crates/a/src/generated.rs", "fn table() {}\n");
        write(
            root,
            "crates/a/src/model.rs",
            "#[cfg(test)]\nmod tests;\n#[test]\nfn check() {}\n",
        );
        write(root, "crates/a/src/model/tests.rs", "fn helper() {}\n");
        write(root, "crates/a/src/elsewhere.rs", "fn helper() {}\n");
        let counted = Counted::read(root, &["crates/a"]).expect("the sources");
        let paths = [
            "crates/a/src/elsewhere.rs",
            "crates/a/src/generated.rs",
            "crates/a/src/lib.rs",
            "crates/a/src/model/tests.rs",
        ];
        let mut found = files(&paths, &[3, 5, 6, 7, 12]);
        counted.filter(&mut found);
        assert_eq!(found.keys().collect::<Vec<_>>(), ["crates/a/src/lib.rs"]);
        let lines: Vec<_> = found["crates/a/src/lib.rs"].lines.all.iter().collect();
        assert_eq!(lines, [&3, &12]);
        assert!(counted.has_code("crates/a/"));
    }

    #[test]
    fn an_entry_without_a_reason_is_refused() {
        let checkout = tempfile::tempdir().expect("a folder");
        let root = checkout.path();
        write(root, EXCLUSIONS, "[[exclude]]\npath = 'a'\nreason = ' '\n");
        assert!(Counted::read(root, &[]).is_err());
    }

    /// Every entry of the repository's list leaves something out.
    #[test]
    fn the_list_of_the_repository_has_no_stale_entry() {
        let root = crate::workspace::workspace_root().expect("the root");
        let counted = Counted::read(&root, &[]).expect("the list");
        let tracked = crate::workspace::git(&root, ["ls-files"]).expect("the files");
        let tracked = String::from_utf8(tracked).expect("UTF-8 paths");
        for entry in &counted.excluded {
            assert!(
                tracked.lines().any(|path| entry.is_match(path)),
                "{entry} matches no file"
            );
        }
    }

    /// Every module of every crate of the repository can be read.
    #[test]
    fn the_sources_of_the_repository_are_read() {
        let root = crate::workspace::workspace_root().expect("the root");
        let graph = crate::verify::graph::WorkspaceGraph::load(&root).expect("the manifests");
        let crates: Vec<_> = graph.crate_dirs().map(|(dir, _)| dir).collect();
        let counted = Counted::read(&root, &crates).expect("the sources");
        assert!(counted.has_code("crates/vlie-xtask/"));
        // A module that `#[cfg(test)] mod tests;` declares.
        assert!(counted.excluded("crates/vlie-xtask/src/report/tests.rs"));
        assert!(!counted.excluded("crates/vlie-xtask/src/report.rs"));
    }
}
