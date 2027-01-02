// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The options a refactoring needs before it can compute its edit
//! (SPC-0370): their declaration, the answers a caller passes, and the
//! checks every answer passes before a provider sees it.

use std::collections::BTreeMap;

use smol_str::SmolStr;
use vlie_core::Language;
use vlie_item_tree::{Name, PrimitiveType, TypeRef};
use vlie_parse_queries::ParseMode;
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;

use crate::rename::is_identifier;
use crate::transaction::TransactionError;

/// The answers to a refactoring's options, by option key.
pub type Answers = BTreeMap<SmolStr, SmolStr>;

/// One value a refactoring needs from the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefactoringOption {
    /// The stable name the answer goes under, such as `newName`.
    pub key: SmolStr,
    /// What to ask the user.
    pub label: String,
    /// What the answer is, which says how it's asked for and checked.
    pub kind: OptionKind,
    /// The answer used when the caller gives none.
    pub default: Option<SmolStr>,
}

/// What an option's answer is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OptionKind {
    /// Free text, which the provider checks, such as with
    /// [`check_identifier`].
    Text,
    /// One of the listed values.
    Choice(Vec<SmolStr>),
    /// A type as the file would write it: a primitive or a class that
    /// resolves from the file, with type arguments and array or nullable
    /// marks.
    TypeName,
    /// A package of the workspace or classpath, or the default package.
    PackageName,
    /// A class that resolves from the file, by simple or qualified name.
    ClassName,
}

/// The refusal of the answer to `key`.
fn invalid(key: &str, reason: impl Into<String>) -> TransactionError {
    TransactionError::InvalidOption {
        key: key.into(),
        reason: reason.into(),
    }
}

/// Refuse `value`, the answer to `key`, unless it can name a declaration of
/// `language`.
///
/// # Errors
///
/// [`TransactionError::InvalidOption`] when it is no identifier or is a
/// keyword.
pub fn check_identifier(
    key: &str,
    value: &str,
    language: Language,
) -> Result<(), TransactionError> {
    if is_identifier(value, language) {
        Ok(())
    } else {
        Err(invalid(key, format!("'{value}' is not a valid identifier")))
    }
}

/// `answers` completed with the defaults of `options`, once every answer
/// suits its option. Text answers are left to the provider.
///
/// # Errors
///
/// [`TransactionError::InvalidOption`] for an answer no option asks for, an
/// option with neither an answer nor a default, or an answer its kind
/// refuses.
pub fn checked(
    db: &dyn Db,
    file: SourceFile,
    options: &[RefactoringOption],
    answers: &Answers,
) -> Result<Answers, TransactionError> {
    if let Some(key) = answers
        .keys()
        .find(|key| options.iter().all(|option| option.key != **key))
    {
        return Err(invalid(key, "the refactoring has no such option"));
    }
    let mut complete = Answers::new();
    for option in options {
        let key = option.key.as_str();
        let value = answers
            .get(key)
            .or(option.default.as_ref())
            .ok_or_else(|| invalid(key, "needs a value"))?;
        match &option.kind {
            OptionKind::Text => {}
            OptionKind::Choice(choices) => {
                if !choices.contains(value) {
                    let choices = choices.join(", ");
                    return Err(invalid(key, format!("'{value}' is not one of {choices}")));
                }
            }
            OptionKind::TypeName => {
                if !is_type(db, file, value) {
                    return Err(invalid(key, format!("'{value}' is not a type known here")));
                }
            }
            OptionKind::PackageName => {
                let language = file.language(db);
                let named =
                    value.is_empty() || value.split('.').all(|part| is_identifier(part, language));
                if !named || !vlie_declaration_index::package_exists(db, language, value) {
                    return Err(invalid(key, format!("there is no package '{value}'")));
                }
            }
            OptionKind::ClassName => {
                if !is_class(db, file, value) {
                    return Err(invalid(key, format!("there is no class '{value}'")));
                }
            }
        }
        complete.insert(option.key.clone(), value.clone());
    }
    Ok(complete)
}

/// Whether the dotted `name` is a class that resolves from `file`.
fn is_class(db: &dyn Db, file: SourceFile, name: &str) -> bool {
    let language = file.language(db);
    if !name.split('.').all(|part| is_identifier(part, language)) {
        return false;
    }
    let mut segments: Vec<Name> = name.split('.').map(Name::new).collect();
    segments
        .pop()
        .is_some_and(|last| resolves_name(db, file, &segments, &last))
}

/// Whether the class `qualifier.name` resolves from the top level of `file`.
fn resolves_name(db: &dyn Db, file: SourceFile, qualifier: &[Name], name: &Name) -> bool {
    let imports = vlie_name_resolution::file_import_map(db, file);
    let type_ref = TypeRef::named(qualifier, name.clone());
    vlie_name_resolution::resolve_type_ref_to_id(db, &imports, &type_ref).is_some()
}

/// Whether `value` is exactly one type of `file`'s language and every
/// class it names resolves from `file`.
fn is_type(db: &dyn Db, file: SourceFile, value: &str) -> bool {
    parsed_type(value.trim(), file.language(db))
        .is_some_and(|type_ref| resolves(db, file, &type_ref))
}

/// The type `value` writes in `language`, or `None` when `value` is more or
/// less than one type.
fn parsed_type(value: &str, language: Language) -> Option<TypeRef> {
    let java = language == Language::Java;
    let (text, path, language) = if java {
        let text = format!("class Probe {{ {value} probe; }}\n");
        (text, "Probe.java", Language::Java)
    } else {
        let text = format!("val probe: {value} = TODO()\n");
        (text, "Probe.kt", Language::Kotlin)
    };
    let parse = vlie_parse_queries::parse_text(path, &text, language, ParseMode::Full);
    if !parse.errors.is_empty() {
        return None;
    }
    let node = parse.cst().descendants().find(|node| {
        if java {
            matches!(
                node.kind(),
                SyntaxKind::CLASS_TYPE | SyntaxKind::PRIMITIVE_TYPE | SyntaxKind::ARRAY_TYPE
            )
        } else {
            matches!(
                node.kind(),
                SyntaxKind::KT_USER_TYPE
                    | SyntaxKind::KT_NULLABLE_TYPE
                    | SyntaxKind::KT_FUNCTION_TYPE
                    | SyntaxKind::KT_PAREN_TYPE
                    | SyntaxKind::KT_DEFINITELY_NON_NULL_TYPE
            )
        }
    })?;
    // The declaration around the probe can parse text that is no type, such
    // as `A A,` in `A A, probe;`, so the type has to be the whole answer.
    if node.text().to_string().trim() != value {
        return None;
    }
    Some(if java {
        vlie_item_tree::java_type_ref(&node)
    } else {
        vlie_item_tree::kotlin_type_ref(&node)
    })
}

/// Whether every class and annotation `type_ref` names resolves from `file`.
fn resolves(db: &dyn Db, file: SourceFile, type_ref: &TypeRef) -> bool {
    // A wildcard is a type argument, never a type of its own.
    if matches!(type_ref.unannotated(), TypeRef::Wildcard { .. }) {
        return false;
    }
    let mut pending = vec![type_ref];
    while let Some(type_ref) = pending.pop() {
        match type_ref {
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                qualifier_args,
                ..
            } => {
                if !resolves_name(db, file, qualifier, name) {
                    return false;
                }
                pending.extend(type_args.iter());
                pending.extend(qualifier_args.iter().flat_map(|args| args.iter()));
            }
            TypeRef::Array { element, .. } => pending.push(element),
            TypeRef::Primitive(primitive) => {
                if *primitive == PrimitiveType::Void {
                    return false;
                }
            }
            TypeRef::Function {
                context,
                receiver,
                params,
                ret,
                ..
            } => {
                pending.extend(context.iter().chain(params.iter()));
                pending.extend(receiver.as_deref());
                pending.push(ret);
            }
            TypeRef::Wildcard { bound } => pending.extend(bound.iter().map(|(_, ty)| &**ty)),
            TypeRef::DefinitelyNonNull(inner) => pending.push(inner),
            TypeRef::Annotated {
                annotations, inner, ..
            } => {
                let known = annotations.iter().all(|annotation| {
                    let qualifier = annotation.qualifier.as_deref().unwrap_or_default();
                    resolves_name(db, file, qualifier, &annotation.name)
                });
                if !known {
                    return false;
                }
                pending.push(inner);
            }
            TypeRef::ClassIdentity { .. }
            | TypeRef::Intersection(_)
            | TypeRef::TypeVariable { .. }
            | TypeRef::Error => {
                return false;
            }
        }
    }
    true
}
