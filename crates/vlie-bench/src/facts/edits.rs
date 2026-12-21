// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An edit's expected outcome, derived from the facts rather than from a second
//! compile (ADR-0487): a signature change breaks its callers' files, and a
//! removed import breaks each use of its type.

use std::collections::BTreeSet;
use std::path::PathBuf;

use super::Facts;
use super::positions::{Location, Site};
use super::schema::{Call, Decl};

/// Whether adding a parameter to `method` makes javac reject each of its
/// `calls` (REQ-3994). A method that overrides, implements or hides a
/// supertype method, or that a call reaches among several overloads, leaves
/// the call resolving to the other method, and javac reports nothing there.
pub(super) fn edit_breaks_every_call<'c>(
    method: &Decl,
    mut calls: impl Iterator<Item = &'c Call>,
) -> bool {
    !method.overrides && calls.all(|c| c.overloads <= 1)
}

impl Facts {
    /// The files a change to the signature of the method declared at `method`
    /// leaves with an error: every file that calls it, in path order. Empty
    /// when no method's name starts at the site, or when javac would still
    /// resolve its calls after the change.
    pub(crate) fn signature_edit_dependents(&self, method: &Site) -> Vec<PathBuf> {
        let file = self.relative(&method.file);
        let Some(decl) = self.decls.iter().find(|d| {
            d.file == file && d.kind == "method" && d.name_range.start() == method.position
        }) else {
            return Vec::new();
        };
        let calls: Vec<&Call> = self
            .calls
            .iter()
            .filter(|c| c.callee == decl.sym && c.callee_file.as_deref() == Some(file.as_str()))
            .collect();
        if !edit_breaks_every_call(decl, calls.iter().copied()) {
            return Vec::new();
        }
        let files: BTreeSet<&str> = calls.iter().map(|c| c.file.as_str()).collect();
        files.into_iter().map(|f| self.absolute(f)).collect()
    }

    /// Where removing the import whose name starts at `import` leaves an error:
    /// each use of the imported type by its simple name in that file. Empty when
    /// no single-type import starts at the site.
    pub(crate) fn removed_import_errors(&self, import: &Site) -> Vec<Location> {
        let file = self.relative(&import.file);
        self.imports
            .iter()
            .find(|i| i.file == file && !i.is_static && i.range.start() == import.position)
            .and_then(|i| i.sym.as_deref())
            .map(|sym| self.import_uses(&file, sym))
            .unwrap_or_default()
    }

    /// The 0-based lines javac reports an error on in `file`, for a planted
    /// error's check and for a clean file, which has none.
    pub(crate) fn error_lines(&self, file: &std::path::Path) -> Vec<u32> {
        let file = self.relative(file);
        let lines: BTreeSet<u32> = self
            .diags
            .iter()
            .filter(|d| d.file == file && d.kind == "error")
            .map(|d| d.line)
            .collect();
        lines.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::super::positions::{Category, Expected};
    use super::super::schema::Pos;
    use super::*;

    /// `A.java` declares one method a line from line 1, each called once from
    /// `B.java` on the same line: `plain` breaks its call when a parameter is
    /// added, `implemented` overrides a supertype method, and `overloaded` is
    /// reached among two overloads.
    fn facts() -> Facts {
        let method = |line: u32, name: &str, overrides: bool| {
            let overrides = if overrides {
                r#","overrides":true"#
            } else {
                ""
            };
            format!(
                r#"{{"k":"decl","file":"A.java","kind":"method","name":"{name}","owner":"p.A","sym":"p.A#{name}()","name_range":[{line},9,{line},20],"range":[{line},4,{line},40],"access":"public","static":false,"top":false{overrides}}}"#
            )
        };
        let call = |line: u32, name: &str, overloads: u32| {
            format!(
                r#"{{"k":"call","file":"B.java","range":[{line},8,{line},19],"caller":"p.B#m()","callee":"p.A#{name}()","callee_kind":"method","callee_file":"A.java","name":"{name}","ctx":"call","paren":[{line},20],"args":[],"overloads":{overloads}}}"#
            )
        };
        let text = [
            method(1, "plain", false),
            method(2, "implemented", true),
            method(3, "overloaded", false),
            call(1, "plain", 1),
            call(2, "implemented", 1),
            call(3, "overloaded", 2),
            r#"{"k":"summary","project":"p","jdk":"25","files":2,"errors":0,"unresolved":0,"max_unresolved":0}"#.to_string(),
        ]
        .join("\n");
        Facts::parse(Path::new("/p"), &text).unwrap()
    }

    fn site(line: u32) -> Site {
        Site {
            file: PathBuf::from("/p/A.java"),
            position: Pos(line, 9),
            expected: Expected::Empty,
        }
    }

    /// REQ-3994: C3 and D2 edit only a method whose calls javac rejects once
    /// a parameter is added; an overriding method and one a call reaches
    /// among overloads leave each call resolving to another method.
    #[test]
    fn a_signature_edit_picks_only_a_method_javac_breaks_every_call_to() {
        let facts = facts();
        let sites = facts.positions(Category::SignatureEdit, 100);
        let picked: Vec<Pos> = sites.iter().map(|s| s.position).collect();
        assert_eq!(picked, vec![Pos(1, 9)]);
        assert_eq!(
            facts.signature_edit_dependents(&site(1)),
            vec![PathBuf::from("/p/B.java")]
        );
        assert!(facts.signature_edit_dependents(&site(2)).is_empty());
        assert!(facts.signature_edit_dependents(&site(3)).is_empty());
    }

    /// Navigation and formatting still draw on every called method.
    #[test]
    fn a_method_with_callers_keeps_overriding_and_overloaded_methods() {
        let facts = facts();
        let sites = facts.positions(Category::MethodWithCallers, 100);
        assert_eq!(sites.len(), 3);
    }
}
