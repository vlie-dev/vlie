// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a script's top level says before any of it runs: where it declares
//! its arguments, and whether it defines `main`.
//!
//! The host reads both from the syntax tree, so no script code runs for an
//! invocation the declaration refuses (REQ-0789).

use starlark::syntax::AstModule;
use starlark::syntax::ast::{AssignTargetP, AstNoPayload, StmtP};

use vlie_script_execution::error::ScriptError;

/// The function a script with arguments defines.
pub(crate) const MAIN: &str = "main";
/// The variable a script without a manifest declares its arguments in.
pub(crate) const ARGS: &str = "ARGS";

type Statement = StmtP<AstNoPayload>;
type Target = AssignTargetP<AstNoPayload>;

/// One way a top level binds a name.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Binding {
    /// `name = value` as a statement of its own, from one byte offset to
    /// another.
    Assigned { start: usize, end: usize },
    /// Any other form: a tuple target, an augmented assignment, or a
    /// function.
    Other,
}

/// The names a script's top level binds.
#[derive(Debug, Default)]
pub(crate) struct TopLevel {
    args: Vec<Binding>,
    has_main: bool,
}

impl TopLevel {
    pub(crate) fn of(module: &AstModule) -> TopLevel {
        let mut found = TopLevel::default();
        // The sandbox dialect refuses module-level branches, loops, and
        // loads. Walk only the module's statements in source order; a
        // function's body binds local names, not module names.
        let mut open = vec![module.statement()];
        while let Some(statement) = open.pop() {
            match &statement.node {
                Statement::Statements(list) => open.extend(list.iter().rev()),
                Statement::Assign(assign) => match &assign.lhs.node {
                    Target::Identifier(name) => {
                        let span = statement.span;
                        let binding = Binding::Assigned {
                            start: span.begin().get() as usize,
                            end: span.end().get() as usize,
                        };
                        found.bind(&name.node.ident, binding);
                    }
                    target => found.bind_target(target),
                },
                Statement::AssignModify(target, _, _) => found.bind_target(&target.node),
                Statement::Def(function) => {
                    found.bind(&function.name.node.ident, Binding::Other);
                }
                // The remaining statement kinds bind no module name in
                // this dialect.
                _ => {}
            }
        }
        found
    }

    fn bind(&mut self, name: &str, binding: Binding) {
        match name {
            ARGS => self.args.push(binding),
            MAIN => self.has_main = true,
            _ => {}
        }
    }

    /// Records the names `target` binds. An index or attribute target
    /// changes a value and binds no name.
    fn bind_target(&mut self, target: &Target) {
        let mut open = vec![target];
        while let Some(target) = open.pop() {
            match target {
                Target::Tuple(parts) => open.extend(parts.iter().map(|part| &part.node)),
                Target::Identifier(name) => self.bind(&name.node.ident, Binding::Other),
                Target::Index(_) | Target::Dot(..) => {}
            }
        }
    }

    /// Whether the top level binds `main`.
    pub(crate) fn has_main(&self) -> bool {
        self.has_main
    }

    /// Whether the top level binds `ARGS` in any form.
    pub(crate) fn declares_args(&self) -> bool {
        !self.args.is_empty()
    }

    /// The one `ARGS = ...` statement of `source`, which this was read from,
    /// after as many line breaks as come before it, so that an error in it
    /// names the right line. `None` for a script that declares none.
    ///
    /// # Errors
    ///
    /// Returns [`ScriptError::Declaration`] for a second binding and for one
    /// that is no plain assignment at the top level.
    pub(crate) fn args_statement(&self, source: &str) -> Result<Option<String>, ScriptError> {
        let (start, end) = match *self.args.as_slice() {
            [] => return Ok(None),
            [Binding::Assigned { start, end }] => (start, end),
            _ => {
                return Err(ScriptError::Declaration(
                    "it must be assigned once, by a statement of its own at the top level"
                        .to_owned(),
                ));
            }
        };
        let (Some(before), Some(statement)) = (source.get(..start), source.get(start..end)) else {
            return Err(ScriptError::Declaration(
                "it lies outside the script".to_owned(),
            ));
        };
        let mut alone = "\n".repeat(before.matches('\n').count());
        alone.push_str(statement);
        Ok(Some(alone))
    }
}
