// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_extension_abi as api;
use vlie_ide_declaration_rendering::api_types::type_text;

/// A function type before `.(` takes parentheses, as `A.(B) -> C` alone
/// would read its receiver as `A`.
#[test]
fn a_function_typed_receiver_is_in_parentheses() {
    let named = |name: &str| api::Type::Class {
        name: name.into(),
        args: Vec::new(),
        nullable: api::Nullness::NotNull,
    };
    let function = |receiver: Option<api::Type>, params: Vec<api::Type>, ret, nullable| {
        api::Type::Function {
            receiver: receiver.map(Box::new),
            params,
            ret: Box::new(ret),
            suspend: false,
            kind: api::FunctionKind::Function,
            nullable,
        }
    };
    let extended = |nullable| {
        let receiver = function(None, vec![named("A")], named("B"), nullable);
        let ty = function(
            Some(receiver),
            Vec::new(),
            named("C"),
            api::Nullness::NotNull,
        );
        type_text(&ty, true)
    };
    assert_eq!(extended(api::Nullness::NotNull), "((A) -> B).() -> C");
    assert_eq!(extended(api::Nullness::Nullable), "((A) -> B)?.() -> C");
}
