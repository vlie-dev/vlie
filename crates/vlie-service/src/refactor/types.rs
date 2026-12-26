// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A semantic type written as a Java or Kotlin type node, qualified or
//! imported as the place it is written requires (REQ-8359, REQ-1440).
//!
//! [`type_node`] writes one type. A [`TypeWriter`] writes the several types
//! of one edit, so that two classes of one simple name don't both ask to be
//! imported.

mod java;
mod kotlin;
pub(crate) mod scope;
#[cfg(test)]
mod tests;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_common::Language;
use vlie_parser::ast::java::Type as JavaTypeNode;
use vlie_parser::ast::kotlin::KtType;
use vlie_parser::{AstNode, SyntaxNode};
use vlie_salsa::{Db, SourceFile};
use vlie_types::Type;

use self::scope::NameScope;
use crate::formatting::FormatOptions;
use crate::imports::ImportBlock;

/// How deeply a type may nest before it is refused, well past what source
/// writes, so a runaway inferred type can't overflow the stack.
const MAX_DEPTH: usize = 64;

/// What the type is written as.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Slot {
    /// The declared type of a local variable that has an initializer, which
    /// Java 10 and later can leave to `var`.
    Local,
    /// Any other type position: a parameter, field, result or type argument.
    Other,
}

/// Where a type is written.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    /// The offset in the file, whose enclosing declarations and local
    /// declarations before it decide what a simple name means there.
    pub at: TextSize,
    /// What the type is written as.
    pub slot: Slot,
}

/// The type node of the file's language.
#[derive(Clone, Debug)]
pub enum TypeSyntax {
    /// A Java type node.
    Java(JavaTypeNode),
    /// A Kotlin type node.
    Kotlin(KtType),
}

impl TypeSyntax {
    /// The untyped node, to print or splice.
    pub fn syntax(&self) -> &SyntaxNode {
        match self {
            Self::Java(node) => node.syntax(),
            Self::Kotlin(node) => node.syntax(),
        }
    }
}

/// A written type and the imports its names rely on.
#[derive(Clone, Debug)]
pub struct TypeNode {
    /// The type node.
    pub syntax: TypeSyntax,
    /// The classes the edit that writes `syntax` has to import, by qualified
    /// name; [`import_edit`] adds them.
    pub imports: Vec<SmolStr>,
}

/// Why source can't write a type at a place.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Unrepresentable {
    /// The type is, or holds, an intersection.
    #[error("an intersection type can't be written")]
    Intersection,
    /// The type is, or holds, an anonymous class or object.
    #[error("an anonymous type has no name")]
    Anonymous,
    /// Only inference can denote the type: the type of `null`, a captured
    /// type in Kotlin, an untyped constant or an unresolved type.
    #[error("the type exists only in type inference")]
    NotDenotable,
    /// Java's `void`, which is a method result and no type node.
    #[error("void is not a type node")]
    Void,
    /// A type parameter or local class that the place doesn't see.
    #[error("the type is not in scope here")]
    OutOfScope,
    /// Both the simple and the qualified name mean something else there, or
    /// a class of the unnamed package can't be named at all.
    #[error("no spelling of the type resolves to it here")]
    Shadowed,
    /// The file can't access the class.
    #[error("the type is not accessible here")]
    Inaccessible,
    /// A name that the file's language level doesn't allow for a type.
    #[error("the type has a name this language level reserves")]
    InvalidName,
}

/// Writes the types of one edit to one place of a file.
pub struct TypeWriter<'db> {
    db: &'db dyn Db,
    file: SourceFile,
    names: NameScope<'db>,
}

impl<'db> TypeWriter<'db> {
    /// A writer for types that go at `at` in `file`.
    pub fn new(db: &'db dyn Db, file: SourceFile, at: TextSize) -> Self {
        Self {
            db,
            file,
            names: NameScope::new(db, file, at),
        }
    }

    /// The type node of `ty` in the file's language.
    ///
    /// # Errors
    /// Returns why source at that place can't write `ty`; the writer keeps
    /// no import of a refused type.
    pub fn write(&mut self, ty: Type<'db>, slot: Slot) -> Result<TypeSyntax, Unrepresentable> {
        let mark = self.names.mark();
        let written = match self.file.language(self.db) {
            Language::Java => {
                java::write(self.db, self.file, &mut self.names, ty, slot).map(TypeSyntax::Java)
            }
            Language::Kotlin | Language::KotlinScript => {
                kotlin::write(self.db, self.file, &mut self.names, ty).map(TypeSyntax::Kotlin)
            }
            _ => Err(Unrepresentable::NotDenotable),
        };
        if written.is_err() {
            self.names.rewind(mark);
        }
        written
    }

    /// The classes the types written so far need imported.
    pub fn imports(&self) -> &[SmolStr] {
        &self.names.imports
    }
}

/// Writes `ty` as a type node for `file` at `scope`: by its simple name where
/// that resolves to it, else by a simple name with an import when the name is
/// free in the file, else by its qualified name.
///
/// # Errors
/// Returns why source at that place can't write `ty`.
pub fn type_node<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    scope: Scope,
    ty: Type<'db>,
) -> Result<TypeNode, Unrepresentable> {
    let mut writer = TypeWriter::new(db, file, scope.at);
    let syntax = writer.write(ty, scope.slot)?;
    Ok(TypeNode {
        syntax,
        imports: writer.names.imports,
    })
}

/// The one edit of `file`'s import block that imports `imports`, laid out by
/// `options`; `None` when there is nothing to add.
pub fn import_edit(
    db: &dyn Db,
    file: SourceFile,
    imports: &[SmolStr],
    options: &FormatOptions,
) -> Option<(TextRange, String)> {
    let text = file.content(db);
    let (range, insert) = ImportBlock::of(db, file).edit(text, &[], imports, options.imports)?;
    Some(crate::formatting::normalize_generated_edit(
        text,
        range,
        insert,
        file.language(db),
        options,
    ))
}
