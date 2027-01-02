// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn declarations_preserve_parameters_receivers_and_bodies() {
    let int = simple("Int");
    let one = expr("1");
    let property = property(Binding::Val, &id("count"), Some(&int), Some(&one));
    round_trip(&property, "class Owner {", "}", "val count: Int = 1");
    round_trip(&property, "fun scope(){", "}", "val count: Int = 1");
    round_trip(
        &self::property(Binding::Var, &id("n"), Some(&int), None),
        "fun scope(){",
        "}",
        "var n: Int",
    );
    let component = destructuring_component(Some(&id("a")), Some(&int));
    let ignored = destructuring_component(None, None);
    round_trip(
        &destructuring_property(Binding::Val, &component, &[ignored], &expr("pair")),
        "fun scope(){",
        "}",
        "val (a: Int, _) = pair",
    );

    let param = parameter(&id("n"), &int, Some(&one));
    round_trip(&param, "fun scope(", ") {}", "n: Int = 1");
    let type_params = [type_parameter(&id("T"), Some(&simple("Any")))];
    let modifiers =
        modifiers(&["private", "inline"]).expect("test source contains the requested node");
    assert!(self::modifiers(&["arbitrary"]).is_none());
    assert!(self::modifiers(&[]).is_none());
    let function = function(Function {
        modifiers: Some(&modifiers),
        name: &id("extend"),
        type_parameters: &type_params,
        receiver: Some(&KtType::KtNullableType(nullable_type(&simple("String")))),
        parameters: &[param],
        return_type: Some(&int),
        body: FunctionBody::Expression(&expr("n")),
    });
    round_trip(
        &function,
        "",
        "",
        "private inline fun <T: Any> String?.extend(n: Int = 1): Int = n",
    );

    let receiver = KtType::KtNullableType(nullable_type(&KtType::KtFunctionType(function_type(
        FunctionType {
            suspend: true,
            receiver: None,
            parameters: &[],
            result: &int,
        },
    ))));
    round_trip(
        &self::function(Function {
            modifiers: None,
            name: &id("invokeOrZero"),
            type_parameters: &[],
            receiver: Some(&receiver),
            parameters: &[],
            return_type: None,
            body: FunctionBody::Expression(&one),
        }),
        "",
        "",
        "fun (suspend () -> Int)?.invokeOrZero() = 1",
    );

    let block = block(&[KtStatement::KtDeclaration(KtDeclaration::KtPropertyDecl(
        property.clone(),
    ))]);
    round_trip(&block, "fun scope()", "", "{ val count: Int = 1 }");
    let block_function = self::function(Function {
        modifiers: None,
        name: &id("scope"),
        type_parameters: &[],
        receiver: None,
        parameters: &[],
        return_type: None,
        body: FunctionBody::Block(&block),
    });
    round_trip(
        &block_function,
        "",
        "",
        "fun scope() { val count: Int = 1 }",
    );

    let members = [
        KtDeclaration::KtPropertyDecl(property),
        KtDeclaration::KtFunDecl(block_function),
    ];
    round_trip(
        &class(ClassKind::Class, &id("Owner"), &members),
        "",
        "",
        "class Owner { val count: Int = 1; fun scope() { val count: Int = 1 } }",
    );
    round_trip(
        &class(ClassKind::Interface, &id("Owner"), &[]),
        "",
        "",
        "interface Owner {}",
    );
    round_trip(
        &object(&id("Singleton"), &members[..1]),
        "",
        "",
        "object Singleton { val count: Int = 1 }",
    );
    round_trip(
        &typealias(
            &id("Identity"),
            &[type_parameter(&id("T"), None)],
            &simple("T"),
        ),
        "",
        "",
        "typealias Identity<T> = T",
    );
}

#[test]
fn interface_function_can_omit_its_body() {
    let signature = function(Function {
        modifiers: None,
        name: &id("get"),
        type_parameters: &[],
        receiver: None,
        parameters: &[],
        return_type: Some(&simple("Int")),
        body: FunctionBody::None,
    });
    let container = class(
        ClassKind::Interface,
        &id("Readable"),
        &[KtDeclaration::KtFunDecl(signature)],
    );
    round_trip(&container, "", "", "interface Readable { fun get(): Int }");
}

#[test]
fn declaration_builders_handle_absent_defaults_and_contextual_type_parameters() {
    let int = simple("Int");
    round_trip(&parameter(&id("n"), &int, None), "fun f(", ") {}", "n: Int");
    for word in ["out", "reified"] {
        let param = type_parameter(&id(word), None);
        round_trip(&param, "fun <", "> f() {}", &format!("`{word}`"));
    }
    round_trip(
        &typealias(&id("Alias"), &[], &int),
        "",
        "",
        "typealias Alias = Int",
    );
}
