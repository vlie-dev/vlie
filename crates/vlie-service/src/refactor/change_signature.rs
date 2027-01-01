// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Rewrites of a function's parameter list and of every call: remove a
//! parameter the body never reads, swap two neighbors, or insert a Kotlin
//! defaulted parameter.
//!
//! An offer reads the declaration only. The calls are searched for when the
//! editor applies the action, so one that can't be rewritten refuses there,
//! with a [`Refusal`] and no edit (REQ-1440).

pub(super) mod call;
pub(crate) mod conflicts;
mod declaration;
mod default_check;
mod defaults;
pub(super) mod doc;
pub(super) mod edits;
pub(super) mod effects;
pub(super) mod hoist;
pub(super) mod list;
mod rewrite;
#[cfg(test)]
mod tests;

use rowan::TextRange;
use serde::{Deserialize, Serialize};
use smol_str::SmolStr;
use vlie_common::{Language, SyntaxKind};
use vlie_parser::AstNode;
use vlie_parser::ast::{java::Expr, kotlin::KtExpr};
use vlie_salsa::{SourceFile, VlieDatabase};

use crate::fixes::{ActionKind, FixData, FixProvider};
use crate::formatting::FormatOptions;
use crate::symbol::SymbolId;
use crate::transaction::{RefactoringTransaction, TransactionError};
use declaration::{Declaration, LANGUAGES};

/// Why the parameters of a function stay as they are.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// The declaration or a call has a syntax error.
    #[error("the code has a syntax error")]
    SyntaxError,
    /// The function is declared in generated source or by a plugin.
    #[error("the function is generated")]
    Generated,
    /// A launcher or the Java runtime calls the function.
    #[error("the runtime calls the function by its name and parameters")]
    EntryPoint,
    /// Native code implements the function.
    #[error("native code implements the function")]
    Native,
    /// The function is an `expect` or an `actual`.
    #[error("an `expect` function and its `actual` functions share their parameters")]
    ExpectActual,
    /// An operator or infix call passes the arguments.
    #[error("an operator or infix function has fixed parameters")]
    Convention,
    /// The function has a context parameter.
    #[error("the function has a context parameter")]
    ContextParameter,
    /// The inserted parameter would duplicate an existing parameter name.
    #[error("the function already has a parameter with that name")]
    DuplicateParameter,
    /// Only a Kotlin function can declare a default value.
    #[error("only a Kotlin function takes a parameter with a default value")]
    NotKotlin,
    /// The inserted parameter's index is past the end of the list.
    #[error("the function has too few parameters for that position")]
    ParameterPosition,
    /// The inserted parameter gives no default expression.
    #[error("the added parameter needs a default value")]
    MissingDefault,
    /// Kotlin rejects the inserted parameter's default expression, or its type
    /// can't be told from the source.
    #[error("the added parameter can't have that default value: {0}")]
    InvalidDefault(SmolStr),
    /// An omitted default cannot be expressed as a Java constant.
    #[error("a Java call needs a default value that cannot be written as a constant")]
    DefaultValue,
    /// A default would read its own parameter or one after it.
    #[error("a default value depends on a parameter that would come after it")]
    DefaultDependency,
    /// Removing an omitted argument would skip evaluation of its default.
    #[error("removing the parameter would skip a default value's effects")]
    DefaultEffect,
    /// The function overrides or implements another, or the other way round.
    #[error("the function overrides or implements another one, or is overridden")]
    Overrides,
    /// A supertype that doesn't resolve can declare the function.
    #[error("a supertype of the function's class doesn't resolve")]
    UnknownSupertype,
    /// A lambda can implement the function.
    #[error("a lambda can implement the function")]
    Lambda,
    /// The function has no body to read the parameter in.
    #[error("the function has no body")]
    NoBody,
    /// The function uses the parameter.
    #[error("the function uses the parameter")]
    Used,
    /// The parameter decides a type argument of a call.
    #[error("the parameter's type decides a type argument of the function")]
    TypeArgument,
    /// A `vararg` parameter keeps its place.
    #[error("a parameter can't move past a `vararg` parameter")]
    Vararg,
    /// A method reference or another use passes no arguments.
    #[error("a use of the function isn't a call, such as a method reference")]
    NotACall,
    /// Generated source calls the function.
    #[error("generated code calls the function")]
    GeneratedCall,
    /// The arguments of a call don't fit the parameters.
    #[error("the arguments of a call don't match the parameters")]
    ArgumentMismatch,
    /// The meaning of a call isn't known.
    #[error("a call doesn't resolve")]
    UnresolvedCall,
    /// An argument has side effects and can't be a statement.
    #[error("an argument with side effects can't stand as a statement")]
    NoStatement,
    /// The call has no place for a statement before it.
    #[error("an argument has side effects, and no statement can go before its call")]
    NoStatementBefore,
    /// The rewrite would change the order of side effects.
    #[error("the arguments of a call would be evaluated in another order")]
    EvaluationOrder,
    /// A name can't be given to an argument of a call.
    #[error("the arguments of a call can't be named")]
    Unnameable,
    /// The inserted parameter would capture a name in the declaration.
    #[error("the added parameter would shadow an existing name")]
    Shadowing,
    /// Another declaration has the new signature.
    #[error("another declaration has the new parameters")]
    SignatureTaken,
    /// The function would override or be overridden.
    #[error("the function would override or be overridden by another one")]
    WouldOverride,
    /// A call could mean another overload.
    #[error("a call could mean another overload of `{0}`")]
    OtherOverload(SmolStr),
    /// A member of the override family is outside workspace sources.
    #[error("an overridden or overriding method is outside workspace sources")]
    LibraryMember,
    /// A method or callable reference would change its functional shape.
    #[error("a method or callable reference would change its signature")]
    MethodReference,
    /// A caller-supplied refactoring option is invalid.
    #[error("invalid signature option: {0}")]
    InvalidOption(SmolStr),
    /// The requested access modifier is illegal for this declaration or family.
    #[error("the requested access modifier is not allowed for this method")]
    InvalidAccess,
    /// A semantic type needed for a generated declaration or local cannot be written.
    #[error("a required type cannot be written in this scope")]
    UnrepresentableType,
    /// The requested signature is identical to the current signature.
    #[error("the new signature matches the current signature")]
    NoChange,
    /// A caller does not catch or declare a newly added checked exception.
    #[error("a caller does not handle newly added checked exception `{0}`")]
    UnhandledException(SmolStr),
}

/// The side a parameter moves to.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MoveDirection {
    /// Before its left neighbor.
    Left,
    /// After its right neighbor.
    Right,
}

/// A change of a parameter list.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Change<'a> {
    /// The parameter at the index goes.
    Remove(usize),
    /// The parameters at the index and after it trade places.
    Swap(usize),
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
pub(crate) struct RemoveParameter;

impl FixProvider for RemoveParameter {
    fn kind(&self) -> ActionKind {
        ActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        LANGUAGES
    }

    fn id(&self, _: &FixData) -> SmolStr {
        SmolStr::new_static("remove-unused-parameter")
    }

    fn offer_range(
        &self,
        db: &VlieDatabase,
        file: SourceFile,
        range: TextRange,
    ) -> Vec<(String, FixData)> {
        offered(db, file, range, |declaration, index, function, name| {
            declaration.is_unused(index).ok()?;
            Some(vec![(
                format!("Remove unused parameter '{name}'"),
                FixData::RemoveParameter {
                    function,
                    index: u32::try_from(index).ok()?,
                    name,
                },
            )])
        })
    }

    fn compute(
        &self,
        _: &[&dyn FixProvider],
        db: &VlieDatabase,
        file: SourceFile,
        data: &FixData,
        _: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let FixData::RemoveParameter {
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
pub(crate) struct MoveParameter;

impl FixProvider for MoveParameter {
    fn kind(&self) -> ActionKind {
        ActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        LANGUAGES
    }

    fn id(&self, data: &FixData) -> SmolStr {
        SmolStr::new_static(match data {
            FixData::MoveParameter {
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
    ) -> Vec<(String, FixData)> {
        offered(db, file, range, |declaration, index, function, name| {
            let position = u32::try_from(index).ok()?;
            Some(
                [MoveDirection::Left, MoveDirection::Right]
                    .into_iter()
                    .filter(|&direction| swap(declaration, index, direction).is_ok())
                    .map(|direction| {
                        (
                            title(&name, direction),
                            FixData::MoveParameter {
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
        _: &[&dyn FixProvider],
        db: &VlieDatabase,
        file: SourceFile,
        data: &FixData,
        _: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let FixData::MoveParameter {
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
type Offers = Vec<(String, FixData)>;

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
    Some(vlie_parser::identifier_name(name.text()).into())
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
