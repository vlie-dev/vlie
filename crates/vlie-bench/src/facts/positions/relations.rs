// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The candidates that follow a relation between facts: labels and their
//! jumps, comments, implementors, callers and imports.

use std::collections::{BTreeMap, BTreeSet};

use rustc_hash::FxHashMap;

use super::super::Facts;
use super::super::schema::Decl;
use super::{Candidate, Expected, Location, Target};

impl Facts {
    /// Each statement label and each `break` and `continue` naming it, each
    /// expecting the label and every use.
    pub(super) fn label_sites(&self) -> Vec<Candidate> {
        let mut out = Vec::new();
        for label in &self.labels {
            let mut occurrences: Vec<Location> = std::iter::once(label.name_range)
                .chain(label.uses.iter().copied())
                .map(|range| self.location(&label.file, range))
                .collect();
            occurrences.sort();
            let target = Target {
                name: label.name.clone(),
                location: Some(self.location(&label.file, label.name_range)),
                class_name: None,
                type_text: None,
                occurrences,
            };
            for range in std::iter::once(label.name_range).chain(label.uses.iter().copied()) {
                out.push((
                    label.file.clone(),
                    range.start(),
                    Expected::Target(target.clone()),
                ));
            }
        }
        out
    }

    /// The word ends inside the comments whose kind `keep` admits.
    pub(super) fn comment_sites(&self, keep: impl Fn(&str) -> bool) -> Vec<Candidate> {
        self.comments
            .iter()
            .filter(|c| keep(&c.kind))
            .filter_map(|c| Some((c.file.clone(), c.inside?, Expected::Empty)))
            .collect()
    }

    pub(super) fn interface_typed_variables(&self) -> Vec<Candidate> {
        let interfaces: FxHashMap<&str, &Decl> = self
            .decls
            .iter()
            .filter(|d| d.kind == "interface")
            .map(|d| (d.sym.as_str(), d))
            .collect();
        let variable_kinds = ["local", "param", "lambda_param", "field"];
        self.refs
            .iter()
            .filter(|r| variable_kinds.contains(&r.target_kind.as_str()))
            .filter_map(|r| {
                let interface = interfaces.get(r.type_sym.as_deref()?)?;
                let target = Target {
                    name: interface.name.clone(),
                    location: Some(self.location(&interface.file, interface.name_range)),
                    class_name: Some(interface.sym.clone()),
                    type_text: r.type_text.clone(),
                    occurrences: Vec::new(),
                };
                Some((r.file.clone(), r.range.start(), Expected::Target(target)))
            })
            .collect()
    }

    /// Each project interface with the classes that implement it, directly or
    /// through a project supertype.
    pub(super) fn implementors(&self) -> Vec<Candidate> {
        let by_sym: BTreeMap<&str, &super::super::schema::SuperFact> =
            self.supers.iter().map(|s| (s.sym.as_str(), s)).collect();
        let mut found: BTreeMap<&str, Vec<Location>> = BTreeMap::new();
        for class in self
            .supers
            .iter()
            .filter(|s| s.kind != "interface" && s.kind != "annotation")
        {
            let mut seen = BTreeSet::new();
            let mut work: Vec<&str> = class.supers.iter().map(String::as_str).collect();
            while let Some(sym) = work.pop() {
                if !seen.insert(sym) {
                    continue;
                }
                if let Some(s) = by_sym.get(sym) {
                    if s.kind == "interface" {
                        found
                            .entry(sym)
                            .or_default()
                            .push(self.location(&class.file, class.name_range));
                    }
                    work.extend(s.supers.iter().map(String::as_str));
                }
            }
        }
        found
            .into_iter()
            .filter_map(|(sym, mut classes)| {
                let interface = by_sym.get(sym)?;
                classes.sort();
                let expected = Expected::Implementors(classes);
                Some((
                    interface.file.clone(),
                    interface.name_range.start(),
                    expected,
                ))
            })
            .collect()
    }

    /// Each project method with every call of it, only those whose every call
    /// a signature edit breaks when `breaking_only` is set.
    pub(super) fn callers(&self, breaking_only: bool) -> Vec<Candidate> {
        let mut calls: FxHashMap<(&str, &str), Vec<&super::super::schema::Call>> =
            FxHashMap::default();
        for c in self.calls.iter().filter(|c| c.callee_kind == "method") {
            if let Some(file) = &c.callee_file {
                calls
                    .entry((file.as_str(), c.callee.as_str()))
                    .or_default()
                    .push(c);
            }
        }
        self.decls
            .iter()
            .filter(|d| d.kind == "method")
            .filter_map(|d| {
                let of = calls.get(&(d.file.as_str(), d.sym.as_str()))?;
                if breaking_only
                    && !super::super::edits::edit_breaks_every_call(d, of.iter().copied())
                {
                    return None;
                }
                let mut found: Vec<Location> =
                    of.iter().map(|c| self.location(&c.file, c.range)).collect();
                found.sort();
                Some((
                    d.file.clone(),
                    d.name_range.start(),
                    Expected::Callers(found),
                ))
            })
            .collect()
    }

    /// Each single-type import of a top-level type with the uses of its type
    /// by simple name in its file. A member type's import is no site:
    /// completion leaves its import out by specification (REQ-4008).
    pub(super) fn imported_types(&self) -> Vec<Candidate> {
        self.imports
            .iter()
            .filter(|i| !i.is_static)
            .filter_map(|i| {
                let sym = i.sym.as_deref().filter(|s| !s.contains('$'))?;
                let uses = self.import_uses(&i.file, sym);
                if uses.is_empty() {
                    return None;
                }
                let name = i.name.rsplit('.').next().unwrap_or(&i.name).to_string();
                let target = Target {
                    name,
                    location: None,
                    class_name: Some(sym.to_string()),
                    type_text: None,
                    occurrences: uses,
                };
                Some((i.file.clone(), i.range.start(), Expected::Target(target)))
            })
            .collect()
    }

    /// The references in `file` that name the type `sym` by its simple name.
    pub(in crate::facts) fn import_uses(&self, file: &str, sym: &str) -> Vec<Location> {
        self.refs
            .iter()
            .filter(|r| r.file == file && r.sym == sym && !r.qualified)
            .map(|r| self.location(&r.file, r.range))
            .collect()
    }
}
