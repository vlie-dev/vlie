// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which declaration a Java annotation annotates, and which annotations a
//! declaration has.

use rustc_hash::FxHashMap;
use vlie_syntax_kind::SyntaxKind;

use super::{Annotation, HasType as _, HasTypeParamList as _, MethodDecl, Type};
use vlie_syntax::parser::{AstNode, SyntaxNode};

/// Every annotation written as a modifier of the declaration `decl`: the
/// annotations in its modifier list and, for a method, the ones between its
/// type parameters and its result (JLS 8.4), in source order.
pub fn modifier_annotations(decl: &SyntaxNode) -> impl Iterator<Item = Annotation> + use<> {
    let listed = decl
        .children()
        .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .flat_map(|list| list.children().filter_map(Annotation::cast));
    let after_type_params = MethodDecl::cast(decl.clone())
        .into_iter()
        .flat_map(|method| method.annotations_after_type_params());
    listed.chain(after_type_params)
}

impl MethodDecl {
    /// The annotations written between the method's type parameters and its
    /// result, as in `<T> @A String m()` (JLS 8.4).
    ///
    /// The tree keeps them at the head of the result's type node, where they
    /// may annotate the type, as `@A String` does, or stand before `void`,
    /// which no annotation can annotate. Either way they modify the method
    /// declaration too, just as an annotation among its modifiers does
    /// (JLS 9.7.4), so [`modifier_annotations`] reads them with the ones in
    /// the method's modifier list.
    fn annotations_after_type_params(&self) -> impl Iterator<Item = Annotation> + use<> {
        self.result_after_type_params().into_iter().flat_map(|ty| {
            ty.syntax()
                .children()
                .take_while(|c| c.kind() == SyntaxKind::ANNOTATION)
                .filter_map(Annotation::cast)
        })
    }

    /// The type node that holds the annotations between the method's type
    /// parameters and its result; `None` for a method without type parameters.
    fn result_after_type_params(&self) -> Option<Type> {
        self.type_param_list()?;
        let mut head = self.type_();
        // `<T> @A String[] m()` annotates the element type of the array.
        while let Some(Type::ArrayType(array)) = head {
            head = array.element_type();
        }
        head
    }
}

/// Finds the declarations that the annotations of a tree annotate.
///
/// Whether an annotation in a type, a type parameter or a record component
/// stands ahead of every other child decides what it annotates. A finder reads
/// that once for all annotations of one such node, so a caller that asks for
/// many annotations keeps one finder for them. It holds nodes of the tree, and
/// like them never crosses a Salsa query.
#[derive(Debug, Default)]
pub struct AnnotatedDeclarations {
    heads: FxHashMap<SyntaxNode, Head>,
    children_read: ReadCounter,
}

#[cfg(feature = "test-utils")]
#[derive(Debug, Default)]
struct ReadCounter(usize);

#[cfg(not(feature = "test-utils"))]
#[derive(Debug, Default)]
struct ReadCounter;

impl ReadCounter {
    #[cfg(feature = "test-utils")]
    fn record(&mut self) {
        self.0 = self.0.saturating_add(1);
    }

    #[cfg(not(feature = "test-utils"))]
    fn record(&mut self) {}
}

/// The annotations at the head of a node that holds annotations beside other
/// children.
#[derive(Clone, Debug)]
struct Head {
    /// The index of the first child node that is no annotation.
    end: usize,
    /// The method these annotations modify, as the ones between its type
    /// parameters and its result.
    method: Option<SyntaxNode>,
}

impl AnnotatedDeclarations {
    /// Number of child nodes read while discovering annotation owners.
    #[cfg(feature = "test-utils")]
    pub fn children_read(&self) -> usize {
        self.children_read.0
    }

    /// The declaration `annotation` is written as a modifier of: the owner
    /// of the modifier list that holds it, or the method whose type
    /// parameters it follows. `None` for an annotation anywhere else, such as
    /// in a type or as an element value, for one a type parameter or record
    /// component holds as a direct child, and for one that ends a file
    /// with no declaration after it, which modifies nothing.
    pub fn modified_by(&mut self, annotation: &Annotation) -> Option<SyntaxNode> {
        let parent = annotation.syntax().parent()?;
        if parent.kind() == SyntaxKind::MODIFIER_LIST {
            return parent
                .parent()
                .filter(|n| !matches!(n.kind(), SyntaxKind::SOURCE_FILE | SyntaxKind::ERROR));
        }
        let head = self.head(parent);
        (annotation.syntax().index() < head.end)
            .then(|| head.method.clone())
            .flatten()
    }

    /// The declaration `annotation` annotates: the one it modifies
    /// ([`Self::modified_by`]), or the type parameter or record
    /// component that holds it. `None` when it stands in a type
    /// position, is another annotation's element value or annotates nothing.
    ///
    /// The tree keeps a declaration's annotations in its modifier list, a
    /// pattern's and a lambda parameter's included, except that a type
    /// parameter and a record component take them as direct children.
    /// There only an annotation ahead of every other child node modifies the
    /// declaration: one after the declared type, as in `int @A ... values`,
    /// annotates the type.
    pub fn annotated_by(&mut self, annotation: &Annotation) -> Option<SyntaxNode> {
        if let Some(decl) = self.modified_by(annotation) {
            return Some(decl);
        }
        let parent = annotation.syntax().parent()?;
        let holds_annotations = matches!(
            parent.kind(),
            SyntaxKind::TYPE_PARAM | SyntaxKind::RECORD_COMPONENT
        );
        (holds_annotations && annotation.syntax().index() < self.head(parent.clone()).end)
            .then_some(parent)
    }

    /// The head of `parent`, read on the first call for it.
    fn head(&mut self, parent: SyntaxNode) -> &Head {
        let children_read = &mut self.children_read;
        self.heads.entry(parent).or_insert_with_key(|parent| {
            let end = parent
                .children()
                .inspect(|_| children_read.record())
                .find(|child| child.kind() != SyntaxKind::ANNOTATION)
                .map_or(usize::MAX, |child| child.index());
            let method = parent
                .ancestors()
                .skip(1)
                .find(|n| n.kind() != SyntaxKind::ARRAY_TYPE)
                .and_then(MethodDecl::cast)
                .filter(|method| {
                    method
                        .result_after_type_params()
                        .is_some_and(|result| result.syntax() == parent)
                })
                .map(|method| method.syntax().clone());
            Head { end, method }
        })
    }
}
