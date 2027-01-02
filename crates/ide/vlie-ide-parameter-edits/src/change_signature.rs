// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Rewrites of a function's parameter list and of every call: remove a
//! parameter the body never reads, swap two neighbors, or insert a Kotlin
//! defaulted parameter.
//!
//! An offer reads the declaration only. The calls are searched for when the
//! editor applies the action, so one that can't be rewritten refuses there,
//! with a [`Refusal`] and no edit (REQ-1440).

pub mod call;
pub mod conflicts;
pub(crate) mod declaration;
mod default_check;
mod defaults;
pub mod doc;
pub mod edits;
pub mod effects;
pub mod hoist;
pub mod list;
mod rewrite;

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_parse_queries::AstNode;
use vlie_parse_queries::ast::{java::Expr, kotlin::KtExpr};
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_syntax_kind::SyntaxKind;

use crate::fixes::{CodeActionData, CodeActionKind, CodeActionProvider};
use crate::formatting::FormatOptions;
use crate::symbol::SymbolId;
use crate::transaction::{RefactoringTransaction, TransactionError};
use declaration::{Declaration, LANGUAGES};

use vlie_ide_edit::code_action_api::MoveDirection;
pub use vlie_ide_edit::code_action_api::Refusal;

/// A change of a parameter list.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Change<'a> {
    /// The parameter at the index goes.
    Remove(usize),
    /// The parameters at the index and after it trade places.
    Swap(usize),
    /// A new Kotlin parameter with a default value is inserted.
    Add(&'a defaults::AddedParameter),
}

impl Change<'_> {
    /// What `parameters` holds once the change is made: one item for each of
    /// the `receivers` that come first, then one for each parameter. `added`
    /// gives the item of an inserted parameter.
    fn apply<T>(
        self,
        receivers: usize,
        mut parameters: Vec<T>,
        added: impl FnOnce(&defaults::AddedParameter) -> T,
    ) -> Vec<T> {
        match self {
            Change::Remove(index) => {
                parameters.remove(index + receivers);
            }
            Change::Swap(left) => parameters.swap(left + receivers, left + receivers + 1),
            Change::Add(parameter) => {
                parameters.insert(parameter.index + receivers, added(parameter));
            }
        }
        parameters
    }
}

/// Insert a defaulted value parameter at `index` in a Kotlin function and
/// update its Java callers. `parameter` is a complete Kotlin parameter declaration
/// including its type and default expression.
///
/// # Errors
///
/// The symbol is stale, the parameter is invalid, or the change cannot
/// preserve the existing calls.
pub fn add_default_parameter(
    db: &VlieDatabase,
    file: SourceFile,
    function: &SymbolId,
    index: usize,
    parameter: &str,
) -> Result<RefactoringTransaction, TransactionError> {
    let declaration = Declaration::named(db, file, function)
        .ok_or_else(|| TransactionError::StaleContent(file.file_id(db)))?;
    declaration.is_free()?;
    let added = defaults::AddedParameter::parse(&declaration, index, parameter)?;
    rewrite::rewrite(
        &declaration,
        Change::Add(&added),
        "Add defaulted parameter".to_owned(),
    )?
    .validate(db)
}

/// Removes a parameter its function never uses.
pub struct RemoveParameter;

impl CodeActionProvider for RemoveParameter {
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        LANGUAGES
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("remove-unused-parameter")
    }

    fn offer_range(
        &self,
        db: &VlieDatabase,
        file: SourceFile,
        range: TextRange,
    ) -> Vec<(String, CodeActionData)> {
        offered(db, file, range, |declaration, index, function, name| {
            declaration.is_unused(index).ok()?;
            Some(vec![(
                format!("Remove unused parameter '{name}'"),
                CodeActionData::RemoveParameter {
                    function,
                    index: u32::try_from(index).ok()?,
                    name,
                },
            )])
        })
    }

    fn compute(
        &self,
        _: &[&dyn CodeActionProvider],
        db: &VlieDatabase,
        file: SourceFile,
        data: &CodeActionData,
        _: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let CodeActionData::RemoveParameter {
            function,
            index,
            name,
        } = data
        else {
            return None;
        };
        Some(
            located(db, file, function, *index, name).and_then(|(declaration, index)| {
                declaration.is_unused(index)?;
                rewrite::rewrite(
                    &declaration,
                    Change::Remove(index),
                    format!("Remove unused parameter '{name}'"),
                )
            }),
        )
    }
}

/// Swaps a parameter with its neighbor.
pub struct MoveParameter;

impl CodeActionProvider for MoveParameter {
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        LANGUAGES
    }

    fn id(&self, data: &CodeActionData) -> SmolStr {
        SmolStr::new_static(match data {
            CodeActionData::MoveParameter {
                direction: MoveDirection::Right,
                ..
            } => "move-parameter:right",
            _ => "move-parameter:left",
        })
    }

    fn offer_range(
        &self,
        db: &VlieDatabase,
        file: SourceFile,
        range: TextRange,
    ) -> Vec<(String, CodeActionData)> {
        offered(db, file, range, |declaration, index, function, name| {
            let position = u32::try_from(index).ok()?;
            Some(
                [MoveDirection::Left, MoveDirection::Right]
                    .into_iter()
                    .filter(|&direction| swap(declaration, index, direction).is_ok())
                    .map(|direction| {
                        (
                            title(&name, direction),
                            CodeActionData::MoveParameter {
                                function: function.clone(),
                                index: position,
                                name: name.clone(),
                                direction,
                            },
                        )
                    })
                    .collect(),
            )
        })
    }

    fn compute(
        &self,
        _: &[&dyn CodeActionProvider],
        db: &VlieDatabase,
        file: SourceFile,
        data: &CodeActionData,
        _: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let CodeActionData::MoveParameter {
            function,
            index,
            name,
            direction,
        } = data
        else {
            return None;
        };
        Some(
            located(db, file, function, *index, name).and_then(|(declaration, index)| {
                let change = swap(&declaration, index, *direction)?;
                rewrite::rewrite(&declaration, change, title(name, *direction))
            }),
        )
    }
}

fn title(name: &str, direction: MoveDirection) -> String {
    let side = match direction {
        MoveDirection::Left => "left",
        MoveDirection::Right => "right",
    };
    format!("Move parameter '{name}' {side}")
}

/// Actions by their titles.
type Offers = Vec<(String, CodeActionData)>;

/// The actions for the parameter `range` stands in, when the function's
/// parameters can change at all.
fn offered(
    db: &VlieDatabase,
    file: SourceFile,
    range: TextRange,
    actions: impl FnOnce(&Declaration<'_>, usize, SymbolId, SmolStr) -> Option<Offers>,
) -> Offers {
    let offer = || {
        let (declaration, index) = Declaration::at(db, file, range)?;
        declaration.is_free().ok()?;
        let function = SymbolId::of(db, &declaration.symbol())?;
        let name = parameter_name(&declaration, index)?;
        actions(&declaration, index, function, name)
    };
    offer().unwrap_or_default()
}

/// The declaration an action was offered for, checked again. The parameter
/// at `index` must still be `name`.
fn located<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    function: &SymbolId,
    index: u32,
    name: &str,
) -> Result<(Declaration<'db>, usize), TransactionError> {
    let stale = || TransactionError::StaleContent(file.file_id(db));
    let declaration = Declaration::named(db, file, function).ok_or_else(stale)?;
    let index = usize::try_from(index)
        .ok()
        .filter(|&index| index < declaration.parameters.len())
        .ok_or_else(stale)?;
    if parameter_name(&declaration, index).is_none_or(|current| current != name) {
        return Err(stale());
    }
    declaration.is_free()?;
    Ok((declaration, index))
}

fn parameter_name(declaration: &Declaration<'_>, index: usize) -> Option<SmolStr> {
    let name = declaration.name(index)?;
    Some(vlie_parse_queries::identifier_name(name.text()).into())
}

/// The swap that moves the parameter at `index` in `direction`.
fn swap(
    declaration: &Declaration<'_>,
    index: usize,
    direction: MoveDirection,
) -> Result<Change<'static>, Refusal> {
    let left = match direction {
        MoveDirection::Left => index.checked_sub(1),
        MoveDirection::Right => (index + 1 < declaration.parameters.len()).then_some(index),
    }
    .ok_or(Refusal::ArgumentMismatch)?;
    if declaration.is_vararg(left) || declaration.is_vararg(left + 1) {
        return Err(Refusal::Vararg);
    }
    declaration.check_default_order(left)?;
    Ok(Change::Swap(left))
}

/// Whether a node of `kind` is an expression of either language.
fn is_expression(kind: SyntaxKind) -> bool {
    Expr::can_cast(kind) || KtExpr::can_cast(kind)
}
