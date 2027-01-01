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
    /// Any other form: a tuple target, an augmented assignment, a loop
    /// variable, a function, or a statement under a condition.
    Other,
}

/// The names a script's top level binds.
#[derive(Debug, Default)]
pub(crate) struct TopLevel {
    args: Vec<Binding>,
    has_main: bool,
    direct_context_main: Option<bool>,
    nested_context_main: bool,
}

impl TopLevel {
    pub(crate) fn of(module: &AstModule) -> TopLevel {
        let mut found = TopLevel::default();
        // Each statement with whether it stands in the module itself, pushed
        // in reverse so statements are visited in source order.
        let mut open = vec![(module.statement(), true)];
        while let Some((statement, direct)) = open.pop() {
            let mut nested = |body| open.push((body, false));
            match &statement.node {
                Statement::Statements(list) => {
                    open.extend(list.iter().rev().map(|each| (each, direct)));
                }
                Statement::Assign(assign) => match &assign.lhs.node {
                    Target::Identifier(name) if direct => {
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
                Statement::If(_, body) => nested(body),
                Statement::IfElse(_, bodies) => {
                    nested(&bodies.1);
                    nested(&bodies.0);
                }
                Statement::For(each) => {
                    found.bind_target(&each.var.node);
                    nested(&each.body);
                }
                Statement::Def(function) => {
                    found.bind(&function.name.node.ident, Binding::Other);
                    if function.name.node.ident == MAIN {
                        let takes_ctx = function.params.len() == 2
                            && function
                                .params
                                .first()
                                .and_then(|param| param.node.ident())
                                .is_some_and(|name| name.node.ident == "ctx");
                        if direct {
                            found.direct_context_main = Some(takes_ctx);
                        } else {
                            found.nested_context_main = takes_ctx;
                        }
                    }
                }
                Statement::Load(load) => {
                    for name in &load.args {
                        found.bind(&name.local.node.ident, Binding::Other);
                    }
                }
                Statement::Break
                | Statement::Continue
                | Statement::Pass
                | Statement::Return(_)
                | Statement::Expression(_) => {}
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

    /// Whether the top level binds `main` in some branch.
    pub(crate) fn has_main(&self) -> bool {
        self.has_main
    }

    /// Whether `main` receives the transform context and arguments.
    pub(crate) fn context_main(&self) -> bool {
        self.direct_context_main.unwrap_or(self.nested_context_main)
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
