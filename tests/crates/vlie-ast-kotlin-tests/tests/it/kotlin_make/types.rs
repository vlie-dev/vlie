// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn types_preserve_segments_projections_and_function_type_grouping() {
    let int = simple("Int");
    let text = simple("String");
    round_trip(
        &simple_type(&id("suspend")),
        "typealias X=",
        "",
        "`suspend`",
    );
    let nullable = KtType::KtNullableType(nullable_type(&text));
    round_trip(&nullable, "typealias X=", "", "String?");
    let definitely = definitely_non_null_type(&simple("T"), &simple("Any"));
    round_trip(&definitely, "fun <T> f(t:", ")=t", "T & Any");
    let projections = [
        type_projection(Projection::Invariant(&int)),
        type_projection(Projection::In(&int)),
        type_projection(Projection::Out(&nullable)),
        type_projection(Projection::Star),
    ];
    let first = id("outer");
    let inner = id("Inner");
    let generic = user_type(
        TypeSegment {
            name: &first,
            arguments: &[],
        },
        &[TypeSegment {
            name: &inner,
            arguments: &projections,
        }],
    );
    round_trip(
        &generic,
        "typealias X=",
        "",
        "outer.Inner<Int, in Int, out String?, *>",
    );
    let param = FunctionTypeParameter {
        name: Some(&id("n")),
        type_: &int,
    };
    let suspended = KtType::KtFunctionType(function_type(FunctionType {
        suspend: true,
        receiver: Some(&nullable),
        parameters: &[param],
        result: &int,
    }));
    round_trip(
        &suspended,
        "typealias X=",
        "",
        "suspend String?.(n: Int) -> Int",
    );
    let parsed = parse_kotlin(
        "typealias X = /* keep */ suspend () -> Int",
        ParseMode::Full,
    );
    let with_comment = parsed
        .tree()
        .syntax()
        .descendants()
        .find_map(KtType::cast)
        .expect("test source contains the requested node");
    round_trip(
        &nullable_type(&with_comment),
        "typealias X=",
        "",
        "(/* keep */ suspend () -> Int)?",
    );
    let plain = KtType::KtFunctionType(function_type(FunctionType {
        suspend: false,
        receiver: None,
        parameters: &[FunctionTypeParameter {
            name: None,
            type_: &int,
        }],
        result: &text,
    }));
    round_trip(&plain, "typealias X=", "", "(Int) -> String");
    round_trip(
        &nullable_type(&plain),
        "typealias X=",
        "",
        "((Int) -> String)?",
    );
    round_trip(
        &nullable_type(&suspended),
        "typealias X=",
        "",
        "(suspend String?.(n: Int) -> Int)?",
    );
    round_trip(
        &function_type(FunctionType {
            suspend: true,
            receiver: Some(&plain),
            parameters: &[],
            result: &int,
        }),
        "typealias X=",
        "",
        "suspend ((Int) -> String).() -> Int",
    );
}

#[test]
fn contextual_type_segments_and_intersections_keep_their_slots() {
    let bound = simple("Any");
    let variable = simple("T");
    let intersection = KtType::KtDefinitelyNonNullType(definitely_non_null_type(&variable, &bound));
    round_trip(
        &nullable_type(&intersection),
        "typealias X=",
        "",
        "(T & Any)?",
    );
    for keyword in ["open", "context", "suspend"] {
        let first = id(keyword);
        let last = id("Member");
        let ty = user_type(
            TypeSegment {
                name: &first,
                arguments: &[],
            },
            &[TypeSegment {
                name: &last,
                arguments: &[],
            }],
        );
        round_trip(&ty, "typealias X=", "", &format!("`{keyword}`.Member"));
    }
    let package = id("pkg");
    let member = id("Owner");
    let arguments = [type_projection(Projection::Invariant(&variable))];
    let qualified = KtType::KtUserType(user_type(
        TypeSegment {
            name: &package,
            arguments: &[],
        },
        &[TypeSegment {
            name: &member,
            arguments: &arguments,
        }],
    ));
    round_trip(
        &function(Function {
            modifiers: None,
            name: &id("extension"),
            type_parameters: &[type_parameter(&id("T"), None)],
            receiver: Some(&qualified),
            parameters: &[],
            return_type: None,
            body: FunctionBody::Expression(&expr("this")),
        }),
        "",
        "",
        "fun <T> pkg.Owner<T>.extension() = this",
    );
}

#[test]
fn contextual_member_type_and_function_receivers() {
    let int = simple("Int");
    let qualifier = id("pkg");
    for word in ["out", "reified", "suspend", "context"] {
        let member = id(word);
        let ty = user_type(
            TypeSegment {
                name: &qualifier,
                arguments: &[],
            },
            &[TypeSegment {
                name: &member,
                arguments: &[],
            }],
        );
        round_trip(&ty, "typealias X=", "", &format!("pkg.{word}"));
    }
    let function_type = KtType::KtFunctionType(function_type(FunctionType {
        suspend: false,
        receiver: None,
        parameters: &[],
        result: &int,
    }));
    let intersection =
        KtType::KtDefinitelyNonNullType(definitely_non_null_type(&simple("T"), &simple("Any")));
    for (receiver, expected) in [
        (&function_type, "fun (() -> Int).f() = 1"),
        (&intersection, "fun (T & Any).f() = 1"),
    ] {
        let declaration = function(Function {
            modifiers: None,
            name: &id("f"),
            type_parameters: &[],
            receiver: Some(receiver),
            parameters: &[],
            return_type: None,
            body: FunctionBody::Expression(&expr("1")),
        });
        round_trip(&declaration, "", "", expected);
    }
}
