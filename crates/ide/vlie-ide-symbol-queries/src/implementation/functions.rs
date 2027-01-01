// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The parameters that a method has in its own language and on the JVM.

use vlie_binary_declarations::kotlin_model::KotlinMemberInfo;
use vlie_item_tree::TypeRef;

use super::*;
use crate::moniker::{compiler_types, declared_function, written_types};

/// What a Kotlin function takes besides its value parameters. One overrides
/// another only in the same shape, whatever the JVM makes of it.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Shape {
    /// How many context parameters it has.
    context: usize,
    extension: bool,
}

/// The parameters of a method.
pub(super) struct Function {
    /// The types the declaration writes, in the order of the JVM: the context
    /// parameters, the receiver and the value parameters.
    pub(super) declared: Vec<TypeRef>,
    /// The types of the parameters that the Kotlin compiler puts behind them:
    /// the continuation of a `suspend` function. Empty for a function in a
    /// body, whose class has no JVM projection.
    compiled: Vec<TypeRef>,
    pub(super) shape: Shape,
    pub(super) suspend: bool,
    pub(super) kotlin: bool,
}

impl Function {
    pub(super) fn of<'db>(
        db: &'db dyn Db,
        view: vlie_declaration_index::ClassViewKey<'db>,
        id: MemberId<'db>,
    ) -> Self {
        let kotlin = crate::spelling::declared_in_kotlin(db, id.owner);
        if let Some(item) = kotlin.then(|| declared_function(db, id)).flatten() {
            return Self::declared(db, view, id, &item);
        }
        let mut function = Self {
            declared: param_type_refs(db, view, id.owner, id.index),
            compiled: Vec::new(),
            shape: Shape::default(),
            suspend: false,
            kotlin,
        };
        if kotlin
            && let Some(KotlinMemberInfo::Function(info)) =
                type_decl(db, view, id.owner).kotlin_member(id.index)
        {
            // The class file lists every parameter of the JVM method.
            function.shape = Shape {
                context: info.context_receivers.len() + info.context_parameters.len(),
                extension: info.receiver.is_some(),
            };
            let written = function.shape.context
                + usize::from(function.shape.extension)
                + info.value_parameters.len();
            function.suspend = is_suspend(db, view, id);
            function.compiled = function
                .declared
                .split_off(written.min(function.declared.len()));
        }
        function
    }

    /// The Kotlin function that the source declares as `item`.
    fn declared<'db>(
        db: &'db dyn Db,
        view: vlie_declaration_index::ClassViewKey<'db>,
        id: MemberId<'db>,
        item: &vlie_item_tree::FunctionItem,
    ) -> Self {
        Self {
            declared: written_types(item),
            compiled: compiler_types(db, view, id.owner, item),
            shape: Shape {
                context: item.context_params.len(),
                extension: item.receiver_type.is_some(),
            },
            suspend: item.modifiers.contains(Modifiers::SUSPEND),
            kotlin: true,
        }
    }

    /// The parameters of the JVM method.
    pub(super) fn jvm(&self) -> Vec<TypeRef> {
        self.declared
            .iter()
            .chain(&self.compiled)
            .cloned()
            .collect()
    }
}

fn is_suspend<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    id: MemberId<'db>,
) -> bool {
    type_decl(db, view, id.owner)
        .member(db, id.index)
        .is_some_and(|member| member.modifiers.contains(Modifiers::SUSPEND))
}

/// The declaration of `member` in source, also in a body.
pub(super) fn declared_item(db: &dyn Db, member: MemberId<'_>) -> Option<MemberItem> {
    let DeclOrigin::Source(file) = member.owner.origin(db) else {
        return crate::navigation::body_member_item(db, member);
    };
    let tree = vlie_item_tree::queries::item_tree(db, db.lookup_file(file)?);
    vlie_declaration_index::class_item_for_fqn(tree, &member.owner.fqn(db))?
        .members
        .get(member.index as usize)
        .cloned()
}
