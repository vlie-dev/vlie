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
use vlie_xtask_core::filesystem::{
    OsFiles,
    effects::{EntryKind, FileSystem},
};

/// The list of what is left out, from the root of the repository.
pub const EXCLUSIONS: &str = ".config/coverage.toml";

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
pub struct Counted {
    excluded: Vec<Regex>,
    /// Files of modules that only a test build compiles.
    test_files: BTreeSet<String>,
    /// The lines of items that only a test build compiles, by file.
    test_lines: BTreeMap<String, Vec<RangeInclusive<u32>>>,
    /// The functions of the product, by file.
    functions: BTreeMap<String, Vec<Function>>,
    /// Files with a test function.
    tests: BTreeSet<String>,
}

/// A function as the source has it, for one that no build instrumented.
struct Function {
    /// Line and column of the start and of the end.
    span: [u32; 4],
    /// Its lines that hold code.
    lines: Vec<u32>,
}

impl Counted {
    /// Reads the list and the modules of the crates in the folders `crates`,
    /// each from the root of the repository and empty for the root crate.
    pub fn read(root: &Path, crates: &[&str]) -> Result<Self> {
        Self::read_with(&OsFiles, root, crates)
    }

    /// Reads the source inventory via a filesystem. Paths are confined to the
    /// workspace, and cyclic module declarations are refused.
    pub fn read_with(files: &dyn FileSystem, root: &Path, crates: &[&str]) -> Result<Self> {
        let root = files.canonicalize(root)?;
        let path = root.join(EXCLUSIONS);
        let text = files
            .read_text(&path)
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
        let mut pending = Vec::new();
        for dir in crates {
            let source = Path::new(dir).join("src");
            let mut crate_roots = vec![source.join("lib.rs"), source.join("main.rs")];
            let bin = root.join(&source).join("bin");
            match files.children(&bin) {
                Ok(entries) => {
                    for path in entries {
                        let file = match files.entry_kind(&path)? {
                            EntryKind::File
                                if path.extension().is_some_and(|extension| extension == "rs") =>
                            {
                                path
                            }
                            EntryKind::Directory => path.join("main.rs"),
                            _ => continue,
                        };
                        crate_roots.push(file.strip_prefix(&root)?.to_owned());
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
            pending.extend(crate_roots.into_iter().map(|file| {
                let children = file.parent().map(Path::to_owned).unwrap_or_default();
                Work::Read(Module {
                    file,
                    children,
                    test: false,
                })
            }));
        }
        let mut active = BTreeSet::new();
        let mut seen = BTreeSet::new();
        while let Some(work) = pending.pop() {
            let Module {
                file,
                children,
                test,
            } = match work {
                Work::Read(module) => module,
                Work::Leave(path) => {
                    active.remove(&path);
                    continue;
                }
            };
            let path = root.join(&file);
            let canonical = match files.canonicalize(&path) {
                Ok(path) => path,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => {
                    return Err(error).with_context(|| format!("resolving {}", path.display()));
                }
            };
            let relative = canonical
                .strip_prefix(&root)
                .with_context(|| format!("module {} is outside the workspace", path.display()))?;
            if files.entry_kind(&canonical)? != EntryKind::File {
                continue;
            }
            ensure!(
                !active.contains(&canonical),
                "cyclic module declaration at {}",
                path.display()
            );
            if !seen.insert((canonical.clone(), children.clone(), test)) {
                continue;
            }
            active.insert(canonical.clone());
            pending.push(Work::Leave(canonical.clone()));
            let modules = counted.module(files, &root, relative, &file, children, test)?;
            pending.extend(modules.into_iter().map(Work::Read));
        }
        Ok(counted)
    }

    /// Reads a module's source, retaining its declaration context for paths.
    fn module(
        &mut self,
        files: &dyn FileSystem,
        root: &Path,
        file: &Path,
        declared: &Path,
        children: PathBuf,
        test: bool,
    ) -> Result<Vec<Module>> {
        let name = slashed(file);
        let text = files
            .read_text(&root.join(file))
            .with_context(|| format!("reading {name}"))?;
        let syntax = syn::parse_file(&text).with_context(|| format!("parsing {name}"))?;
        let test = test || syntax.attrs.iter().any(is_test_only);
        let mut items = Items {
            source: text.lines().collect(),
            root,
            files,
            outer: declared.parent().map(Path::to_owned).unwrap_or_default(),
            children,
            inline: 0,
            test,
            test_lines: Vec::new(),
            functions: Vec::new(),
            has_tests: false,
            modules: Vec::new(),
        };
        items.visit_file(&syntax);
        if items.has_tests {
            self.tests.insert(name.clone());
        }
        if test {
            // A file shared with a production module is product code.
            if !self.functions.contains_key(&name) {
                self.test_files.insert(name);
            }
        } else {
            self.test_files.remove(&name);
            self.functions.insert(name.clone(), items.functions);
            self.test_lines.insert(name, items.test_lines);
        }
        Ok(items.modules)
    }

    /// The configured exclusion patterns of this inventory.
    pub fn exclusions(&self) -> impl Iterator<Item = &Regex> {
        self.excluded.iter()
    }

    pub fn excluded(&self, path: &str) -> bool {
        self.test_files.contains(path) || self.excluded.iter().any(|entry| entry.is_match(path))
    }

    /// Whether a file below `prefix` has a function that is counted.
    pub fn has_code(&self, prefix: &str) -> bool {
        self.functions.iter().any(|(file, functions)| {
            file.starts_with(prefix) && !functions.is_empty() && !self.excluded(file)
        })
    }

    /// Whether a file below `prefix` has a test.
    pub fn has_tests(&self, prefix: &str) -> bool {
        self.tests.iter().any(|file| file.starts_with(prefix))
    }

    /// Adds to `files`, as not run, every function of the product in a file
    /// that `wanted` takes and of which `files` has no line: a module or a
    /// generic function that no build instrumented.
    pub fn add_uninstrumented(&self, files: &mut Files, wanted: impl Fn(&str) -> bool) {
        for (path, functions) in &self.functions {
            if self.excluded(path) || !wanted(path) {
                continue;
            }
            let test = self.test_lines.get(path).map_or(&[][..], Vec::as_slice);
            for function in functions {
                let [start, column, end, end_column] = function.span;
                let known = files
                    .get(path)
                    .is_some_and(|file| file.lines.all.range(start..=end).next().is_some());
                if known {
                    continue;
                }
                let file = files.entry(path.clone()).or_default();
                let product = |line: &&u32| !test.iter().any(|range| range.contains(line));
                for &line in function.lines.iter().filter(product) {
                    file.lines.add(line, false);
                }
                file.regions.add([start, column, end, end_column], false);
                file.functions.add([start, column], false);
            }
        }
    }

    /// Leaves in `files` only what is counted.
    pub fn filter(&self, files: &mut Files) {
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

enum Work {
    Read(Module),
    Leave(PathBuf),
}

/// Walks the items of one file.
struct Items<'a> {
    /// The lines of the file.
    source: Vec<&'a str>,
    /// The checkout, which the paths below start from.
    root: &'a Path,
    files: &'a dyn FileSystem,
    /// The folder that a `#[path]` outside an inline module starts from.
    outer: PathBuf,
    /// The folder of the modules declared here.
    children: PathBuf,
    /// How many inline modules are around.
    inline: usize,
    test: bool,
    test_lines: Vec<RangeInclusive<u32>>,
    functions: Vec<Function>,
    has_tests: bool,
    modules: Vec<Module>,
}

impl Items<'_> {
    /// Records an item with `attributes` that spans `span`, and returns
    /// whether only a test build compiles it.
    fn enter(&mut self, attributes: &[Attribute], span: Span) -> bool {
        let test = attributes.iter().any(is_test_only);
        self.has_tests |= attributes.iter().any(is_test);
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

    /// Records a function of the product. One inside another is part of it.
    fn function(&mut self, signature: &syn::Signature, block: &syn::Block) {
        if self.test {
            return;
        }
        let number = |value: usize| u32::try_from(value).unwrap_or(u32::MAX);
        let start = signature.span().start();
        let end = block.span().end();
        let span = [
            number(start.line),
            number(start.column + 1),
            number(end.line),
            number(end.column + 1),
        ];
        let inside = |outer: &Function| {
            let [line, column, end, end_column] = outer.span;
            (line, column) <= (span[0], span[1]) && (span[2], span[3]) <= (end, end_column)
        };
        if self.functions.iter().any(inside) {
            return;
        }
        let lines = (span[0]..=span[2])
            .filter(|&line| {
                let text = self
                    .source
                    .get(line as usize - 1)
                    .map_or("", |text| text.trim());
                !text.is_empty() && !text.starts_with("//")
            })
            .collect();
        self.functions.push(Function { span, lines });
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
                let nested = self.children.join(name).join("mod.rs");
                let is_file = |file: &Path| self.files.file_len(&self.root.join(file)).is_some();
                let file = if is_file(&flat) || !is_file(&nested) {
                    flat
                } else {
                    nested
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

impl<'ast> Visit<'ast> for Items<'_> {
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

    fn visit_item(&mut self, item: &'ast syn::Item) {
        if matches!(item, syn::Item::Mod(_)) || !self.enter(item_attributes(item), item.span()) {
            visit::visit_item(self, item);
        }
    }

    fn visit_impl_item(&mut self, item: &'ast syn::ImplItem) {
        let attributes = match item {
            syn::ImplItem::Const(item) => &item.attrs,
            syn::ImplItem::Fn(item) => &item.attrs,
            syn::ImplItem::Type(item) => &item.attrs,
            syn::ImplItem::Macro(item) => &item.attrs,
            _ => return,
        };
        if !self.enter(attributes, item.span()) {
            visit::visit_impl_item(self, item);
        }
    }

    fn visit_trait_item(&mut self, item: &'ast syn::TraitItem) {
        let attributes = match item {
            syn::TraitItem::Const(item) => &item.attrs,
            syn::TraitItem::Fn(item) => &item.attrs,
            syn::TraitItem::Type(item) => &item.attrs,
            syn::TraitItem::Macro(item) => &item.attrs,
            _ => return,
        };
        if !self.enter(attributes, item.span()) {
            visit::visit_trait_item(self, item);
        }
    }

    fn visit_stmt(&mut self, statement: &'ast syn::Stmt) {
        let attributes: &[Attribute] = match statement {
            syn::Stmt::Local(local) => &local.attrs,
            syn::Stmt::Macro(call) => &call.attrs,
            syn::Stmt::Expr(expression, _) => expression_attributes(expression),
            syn::Stmt::Item(_) => &[],
        };
        if !self.enter(attributes, statement.span()) {
            visit::visit_stmt(self, statement);
        }
    }

    fn visit_arm(&mut self, arm: &'ast syn::Arm) {
        if !self.enter(&arm.attrs, arm.span()) {
            visit::visit_arm(self, arm);
        }
    }

    fn visit_field_value(&mut self, field: &'ast syn::FieldValue) {
        if !self.enter(&field.attrs, field.span()) {
            visit::visit_field_value(self, field);
        }
    }

    fn visit_item_fn(&mut self, function: &'ast syn::ItemFn) {
        self.function(&function.sig, &function.block);
        visit::visit_item_fn(self, function);
    }

    fn visit_impl_item_fn(&mut self, function: &'ast syn::ImplItemFn) {
        self.function(&function.sig, &function.block);
        visit::visit_impl_item_fn(self, function);
    }

    fn visit_trait_item_fn(&mut self, function: &'ast syn::TraitItemFn) {
        if let Some(block) = &function.default {
            self.function(&function.sig, block);
        }
        visit::visit_trait_item_fn(self, function);
    }
}

fn item_attributes(item: &syn::Item) -> &[Attribute] {
    use syn::Item;
    match item {
        Item::Const(item) => &item.attrs,
        Item::Enum(item) => &item.attrs,
        Item::ExternCrate(item) => &item.attrs,
        Item::Fn(item) => &item.attrs,
        Item::ForeignMod(item) => &item.attrs,
        Item::Impl(item) => &item.attrs,
        Item::Macro(item) => &item.attrs,
        Item::Static(item) => &item.attrs,
        Item::Struct(item) => &item.attrs,
        Item::Trait(item) => &item.attrs,
        Item::TraitAlias(item) => &item.attrs,
        Item::Type(item) => &item.attrs,
        Item::Union(item) => &item.attrs,
        Item::Use(item) => &item.attrs,
        _ => &[],
    }
}

/// The attributes of the expressions that stand alone as a statement.
fn expression_attributes(expression: &Expr) -> &[Attribute] {
    match expression {
        Expr::Assign(e) => &e.attrs,
        Expr::Binary(e) => &e.attrs,
        Expr::Block(e) => &e.attrs,
        Expr::Call(e) => &e.attrs,
        Expr::ForLoop(e) => &e.attrs,
        Expr::If(e) => &e.attrs,
        Expr::Loop(e) => &e.attrs,
        Expr::Macro(e) => &e.attrs,
        Expr::Match(e) => &e.attrs,
        Expr::MethodCall(e) => &e.attrs,
        Expr::Return(e) => &e.attrs,
        Expr::Try(e) => &e.attrs,
        Expr::Unsafe(e) => &e.attrs,
        Expr::While(e) => &e.attrs,
        _ => &[],
    }
}

/// `a/b/../c` as `a/c`.
fn normalized(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        if component == std::path::Component::ParentDir {
            if result.file_name().is_some_and(|name| name != "..") {
                result.pop();
            } else {
                result.push(component);
            }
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

/// `#[test]`, or a test attribute of a library such as `#[tokio::test]`.
fn is_test(attribute: &Attribute) -> bool {
    let last = attribute.path().segments.last();
    last.is_some_and(|last| last.ident == "test")
}

/// A test, or a `cfg` that holds only in a test build.
fn is_test_only(attribute: &Attribute) -> bool {
    if is_test(attribute) {
        return true;
    }
    attribute.path().is_ident("cfg")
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
