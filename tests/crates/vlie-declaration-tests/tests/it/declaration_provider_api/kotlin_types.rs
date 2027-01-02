// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin signatures that a class's metadata states.

use std::sync::Arc;

use vlie_binary_declarations::kotlin_model::{
    KotlinClassifier, KotlinMemberInfo, KotlinModality, KotlinPropertyRole, KotlinType,
    KotlinTypeParameter, KotlinTypeProjection, KotlinVariance,
};
use vlie_binary_declarations::{ClassStub, MemberStub, TypeArg, TypeRef as StubRef};
use vlie_declaration_index::decl_provider::kotlin_types::{
    restore_erased_argument, restore_erased_type, state_nullness,
};
use vlie_declaration_types::SupertypeTypeArg;
use vlie_declaration_types::kotlin_types::KotlinMemberDeclaration;
use vlie_salsa::TestDb;

use super::{
    class_id, function_member, invariant, kotlin_constructor, kotlin_function, kotlin_parameter,
    kotlin_property, kotlin_stub, kt, kt_nullable, kt_of, method, projected, property_member, show,
    show_arg, shown, stub, stub_decl,
};

/// A class with the signatures the tests below read: a function, a property,
/// a constructor, the getter of the property, a method no Kotlin declaration
/// names and a bridge.
fn signatures() -> ClassStub {
    let mut function = kotlin_function("f");
    function.modality = KotlinModality::Abstract;
    function.receiver = Some(kt("p.Receiver"));
    function.context_receivers = vec![kt("p.Legacy")];
    function.context_parameters = vec![kotlin_parameter("scope", kt("p.Scope"))];
    let mut rest = kotlin_parameter(
        "rest",
        kt_of(
            "kotlin.Array",
            vec![projected(KotlinVariance::Out, kt_nullable("kotlin.String"))],
        ),
    );
    rest.vararg_element_type = Some(kt_nullable("kotlin.String"));
    function.value_parameters = vec![kotlin_parameter("count", kt("kotlin.Int")), rest];
    function.return_type = kt_nullable("kotlin.Long");
    function.type_parameters = vec![KotlinTypeParameter {
        id: 0,
        name: "T".into(),
        variance: KotlinVariance::Invariant,
        reified: true,
        upper_bounds: vec![kt("p.Bound")],
        annotations: Vec::new(),
    }];

    let mut property = kotlin_property("size", kt("kotlin.Int"));
    property.modality = KotlinModality::Open;
    property.receiver = Some(kt_nullable("p.Receiver"));
    property.context_parameters = vec![kotlin_parameter("scope", kt("p.Scope"))];

    let constructor = kotlin_constructor(vec![kotlin_parameter("seed", kt("kotlin.Long"))]);
    let with_info = |name: &str, info| MemberStub {
        kotlin_info: Some(info),
        ..method(name)
    };
    let mut stub = kotlin_stub("p.C", |_| {});
    stub.members = vec![
        function_member(function),
        property_member(property, None),
        with_info(
            "<init>",
            KotlinMemberInfo::Constructor(Box::new(constructor)),
        ),
        with_info(
            "getSize",
            KotlinMemberInfo::PropertyPart {
                property: "size".into(),
                role: KotlinPropertyRole::Getter,
            },
        ),
        method("unlisted"),
        with_info(
            "f$default",
            KotlinMemberInfo::DefaultBridge { of: "f".into() },
        ),
    ];
    stub
}

const FUNCTION: u32 = 0;
const PROPERTY: u32 = 1;
const CONSTRUCTOR: u32 = 2;
const GETTER: u32 = 3;
const UNLISTED: u32 = 4;
const BRIDGE: u32 = 5;
const PAST_THE_END: u32 = 6;

#[test]
fn metadata_says_what_each_member_declares() {
    let decl = stub_decl(signatures());
    let declared = |index| match decl.kotlin_declaration(index) {
        Some(KotlinMemberDeclaration::Declared(d)) => {
            format!("{} final={} abstract={}", d.name, d.is_final, d.is_abstract)
        }
        Some(KotlinMemberDeclaration::Generated) => "generated".to_owned(),
        None => "no metadata".to_owned(),
    };
    for (index, expected) in [
        (FUNCTION, "f final=false abstract=true"),
        (PROPERTY, "size final=false abstract=false"),
        (CONSTRUCTOR, "generated"),
        (GETTER, "generated"),
        (UNLISTED, "generated"),
        (BRIDGE, "generated"),
    ] {
        assert_eq!(declared(index), expected, "member {index}");
    }

    let mut java = stub("p.Java");
    java.members = vec![method("run")];
    assert!(stub_decl(java).kotlin_declaration(0).is_none());

    let mut last = signatures();
    let Some(KotlinMemberInfo::Function(function)) = &mut last.members[0].kotlin_info else {
        panic!("the first member is the function");
    };
    function.modality = KotlinModality::Final;
    let Some(KotlinMemberDeclaration::Declared(d)) = stub_decl(last).kotlin_declaration(0) else {
        panic!("a declared function");
    };
    assert!(d.is_final && !d.is_abstract);
}

#[test]
fn a_kotlin_signature_keeps_receiver_context_and_value_parameters_apart() {
    let decl = stub_decl(signatures());
    let all = [
        FUNCTION,
        PROPERTY,
        CONSTRUCTOR,
        GETTER,
        UNLISTED,
        BRIDGE,
        PAST_THE_END,
    ];

    let receivers = all.map(|index| decl.kotlin_receiver_type(index).as_ref().map(show));
    assert_eq!(receivers[0].as_deref(), Some("p.Receiver!"));
    assert_eq!(receivers[1].as_deref(), Some("p.Receiver?"));
    assert!(receivers[2..].iter().all(Option::is_none), "{receivers:?}");

    let contexts = all.map(|index| shown(&decl.kotlin_context_parameter_types(index)));
    assert_eq!(contexts[0], ["p.Legacy!", "p.Scope!"]);
    assert!(contexts[1..].iter().all(Vec::is_empty), "{contexts:?}");

    let returns = all.map(|index| decl.kotlin_return_type(index).as_ref().map(show));
    assert_eq!(returns[0].as_deref(), Some("kotlin.Long?"));
    assert_eq!(returns[1].as_deref(), Some("kotlin.Int!"));
    assert!(returns[2..].iter().all(Option::is_none), "{returns:?}");
}

#[test]
fn value_parameters_read_a_vararg_as_an_array_of_its_element() {
    let decl = stub_decl(signatures());
    let parameters = |index| decl.kotlin_value_parameters(index).map(|p| shown(&p));
    let names = |index| decl.kotlin_value_parameter_names(index);
    let none = || None::<Vec<String>>;

    let owned = |names: &[&str]| Some(names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>());
    assert_eq!(
        parameters(FUNCTION),
        owned(&["kotlin.Int!", "kotlin.String?[]"])
    );
    assert_eq!(names(FUNCTION), owned(&["count", "rest"]));
    assert_eq!(parameters(CONSTRUCTOR), owned(&["kotlin.Long!"]));
    assert_eq!(names(CONSTRUCTOR), owned(&["seed"]));
    for index in [PROPERTY, GETTER, UNLISTED, BRIDGE, PAST_THE_END] {
        assert_eq!(parameters(index), none(), "member {index}");
        assert_eq!(names(index), none(), "member {index}");
    }
}

#[test]
fn a_callable_has_its_own_type_parameters_and_a_constructor_has_none() {
    let decl = stub_decl(signatures());
    let parameters = decl
        .kotlin_type_parameters(FUNCTION)
        .expect("a function's parameters");
    let [parameter] = parameters.as_slice() else {
        panic!("one type parameter: {parameters:?}");
    };
    assert_eq!(parameter.name.as_str(), "T");
    assert!(parameter.is_reified && !parameter.is_only_input_types);
    assert_eq!(shown(&parameter.bounds), ["p.Bound!"]);
    assert_eq!(
        decl.kotlin_type_parameters(PROPERTY).as_deref(),
        Some(&[][..])
    );
    for index in [CONSTRUCTOR, GETTER, UNLISTED, BRIDGE, PAST_THE_END] {
        assert!(
            decl.kotlin_type_parameters(index).is_none(),
            "member {index}"
        );
    }
}

fn raw(ty: KotlinType) -> KotlinType {
    KotlinType { is_raw: true, ..ty }
}

#[test]
fn erased_arguments_come_back_only_where_the_signature_lost_them() {
    let list = || StubRef::simple("java.util.List");
    let of =
        |ty: &str| StubRef::generic("java.util.List", vec![TypeArg::Type(StubRef::simple(ty))]);
    let nothings = || {
        kt_of(
            "kotlin.collections.List",
            vec![invariant(kt("kotlin.Nothing"))],
        )
    };
    let array = |ty: KotlinType| kt_of("kotlin.Array", vec![invariant(ty)]);
    let star_array = kt_of("kotlin.Array", vec![KotlinTypeProjection::Star]);
    let variable = StubRef::TypeVariable("T".into());
    let cases = [
        (
            "one argument",
            list(),
            nothings(),
            Some(of("kotlin.Nothing")),
        ),
        ("an argument it has", of("java.lang.Void"), nothings(), None),
        ("a raw type", list(), raw(nothings()), None),
        (
            "no argument to restore",
            list(),
            kt("kotlin.collections.List"),
            None,
        ),
        (
            "another number of arguments",
            StubRef::generic("p.Pair", vec![TypeArg::Wildcard { bound: None }; 2]),
            kt_of("p.Pair", vec![invariant(kt("kotlin.Nothing"))]),
            None,
        ),
        (
            "an array of arrays",
            StubRef::array(list(), 2),
            array(array(nothings())),
            Some(StubRef::array(of("kotlin.Nothing"), 2)),
        ),
        (
            "an array of lower rank",
            StubRef::array(list(), 2),
            array(nothings()),
            None,
        ),
        (
            "an array of a projection",
            StubRef::array(list(), 1),
            star_array,
            None,
        ),
        ("no array", StubRef::array(list(), 1), nothings(), None),
        ("a type variable", variable, nothings(), None),
    ];
    for (case, written, metadata, expected) in cases {
        assert_eq!(restore_erased_type(&written, &metadata), expected, "{case}");
    }
}

#[test]
fn an_erased_argument_keeps_the_projection_it_is_written_with() {
    let list = || StubRef::simple("java.util.List");
    let of_nothing = || {
        StubRef::generic(
            "java.util.List",
            vec![TypeArg::Type(StubRef::simple("kotlin.Nothing"))],
        )
    };
    let metadata = |ty: fn(KotlinType) -> KotlinType| {
        invariant(ty(kt_of(
            "kotlin.collections.List",
            vec![invariant(kt("kotlin.Nothing"))],
        )))
    };
    let same: fn(KotlinType) -> KotlinType = |ty| ty;
    let extends = |bound| TypeArg::Wildcard { bound: Some(bound) };
    let lower = |bound| TypeArg::SuperWildcard { bound };
    for (written, expected) in [
        (TypeArg::Type(list()), TypeArg::Type(of_nothing())),
        (extends(list()), extends(of_nothing())),
        (lower(list()), lower(of_nothing())),
    ] {
        assert_eq!(
            restore_erased_argument(&written, &metadata(same)),
            Some(expected)
        );
        assert_eq!(restore_erased_argument(&written, &metadata(raw)), None);
        assert_eq!(
            restore_erased_argument(&written, &KotlinTypeProjection::Star),
            None
        );
    }
    // `?` stands for the type only when metadata states one that isn't raw.
    let open = TypeArg::Wildcard { bound: None };
    assert_eq!(
        restore_erased_argument(&open, &invariant(kt("p.A"))),
        Some(TypeArg::Type(StubRef::simple("p.A")))
    );
    assert_eq!(
        restore_erased_argument(&open, &invariant(raw(kt("p.A")))),
        None
    );
}

#[test]
fn a_written_enclosing_type_is_restored_in_place() {
    let inner = |outer: KotlinType| KotlinType {
        outer: Some(Box::new(outer)),
        ..kt("p.Out$In")
    };
    let out_of = |ty: &str| StubRef::generic("p.Out", vec![TypeArg::Type(StubRef::simple(ty))]);
    let metadata = inner(kt_of("p.Out", vec![invariant(kt("kotlin.Nothing"))]));
    let written = StubRef::inner("p.Out$In", vec![], Some(StubRef::generic("p.Out", vec![])));
    assert_eq!(
        restore_erased_type(&written, &metadata),
        Some(StubRef::inner(
            "p.Out$In",
            vec![],
            Some(out_of("kotlin.Nothing"))
        ))
    );
    let whole = StubRef::inner("p.Out$In", vec![], Some(out_of("p.A")));
    assert_eq!(restore_erased_type(&whole, &metadata), None);

    // Restoring the class's own argument leaves the enclosing type alone.
    let both = KotlinType {
        arguments: vec![invariant(kt("kotlin.Nothing"))],
        ..inner(kt_of("p.Out", vec![invariant(kt("p.A"))]))
    };
    assert_eq!(
        restore_erased_type(&whole, &both),
        Some(StubRef::inner(
            "p.Out$In",
            vec![TypeArg::Type(StubRef::simple("kotlin.Nothing"))],
            Some(out_of("p.A"))
        ))
    );
}

#[test]
fn nullness_is_stated_at_every_depth_the_metadata_matches() {
    let db = TestDb::new();
    let db = db.db();
    let class = |package: &str, path: &[&str], arguments: Vec<_>| {
        SupertypeTypeArg::Concrete(class_id(db, package, path), Arc::from(arguments), None)
    };
    let text = || class("java.lang", &["String"], vec![]);
    let list = |argument| class("java.util", &["List"], vec![argument]);
    let nullable = || kt_nullable("kotlin.String");
    let kt_list = |ty| kt_of("kotlin.collections.List", vec![invariant(ty)]);
    let array = |ty| SupertypeTypeArg::Array(Arc::new(ty));
    let extends = |ty| SupertypeTypeArg::Extends(Arc::new(ty));
    let lower = |ty| SupertypeTypeArg::Super(Arc::new(ty));
    let flexible = |ty: KotlinType| KotlinType {
        flexible_upper_bound: Some(Box::new(ty.clone())),
        ..ty
    };
    let inner =
        |outer| SupertypeTypeArg::Concrete(class_id(db, "p", &["Out", "In"]), Arc::from([]), outer);
    let non_null_parameter = || {
        let mut ty = kt("");
        ty.classifier = KotlinClassifier::TypeParameter {
            id: 0,
            name: "T".into(),
        };
        ty.definitely_non_null = true;
        ty
    };
    let kt_inner = KotlinType {
        outer: Some(Box::new(kt_of("p.Out", vec![invariant(nullable())]))),
        ..kt("p.Out$In")
    };
    let out = || Some(Arc::new(class("p", &["Out"], vec![text()])));
    let cases = [
        (extends(text()), nullable(), "? extends java.lang.String?"),
        (
            lower(list(text())),
            kt_list(nullable()),
            "? super java.util.List<java.lang.String?>!",
        ),
        (
            array(text()),
            kt_of("kotlin.Array", vec![invariant(nullable())]),
            "java.lang.String?[]!",
        ),
        // `IntArray` has no argument to state.
        (array(text()), kt("kotlin.IntArray"), "java.lang.String[]!"),
        (
            list(text()),
            kt("kotlin.collections.List"),
            "java.util.List<java.lang.String>!",
        ),
        (
            list(text()),
            flexible(kt_list(nullable())),
            "java.util.List<java.lang.String?>",
        ),
        (SupertypeTypeArg::OwnTypeParam(0), nullable(), "#0?"),
        (SupertypeTypeArg::OwnTypeParam(0), kt("kotlin.String"), "#0"),
        // `T & Any` holds no null, whatever replaces `T`.
        (
            SupertypeTypeArg::OwnTypeParam(0),
            non_null_parameter(),
            "#0!",
        ),
        (
            list(SupertypeTypeArg::OwnTypeParam(0)),
            kt_list(non_null_parameter()),
            "java.util.List<#0!>!",
        ),
        (SupertypeTypeArg::Wildcard, nullable(), "?"),
        (
            inner(out()),
            kt_inner.clone(),
            "p.Out<java.lang.String?>!~p.Out.In!",
        ),
        (inner(None), kt_inner, "p.Out.In!"),
        (
            inner(out()),
            kt("p.Out$In"),
            "p.Out<java.lang.String>~p.Out.In!",
        ),
    ];
    for (argument, written, expected) in cases {
        assert_eq!(
            show_arg(db, &state_nullness(db, argument, &invariant(written))),
            expected
        );
    }
    let star = state_nullness(db, list(text()), &KotlinTypeProjection::Star);
    assert_eq!(show_arg(db, &star), "java.util.List<java.lang.String>");
}

#[test]
fn a_function_argument_falls_back_to_its_class_when_the_parts_disagree() {
    let db = TestDb::new();
    let db = db.db();
    let class = |package: &str, name: &str, arguments: Vec<_>| {
        SupertypeTypeArg::Concrete(class_id(db, package, &[name]), Arc::from(arguments), None)
    };
    let a = || class("p", "A", vec![]);
    let b = || class("p", "B", vec![]);
    let object = || class("java.lang", "Object", vec![]);
    let lower = |ty| SupertypeTypeArg::Super(Arc::new(ty));
    let function = |arguments| class("kotlin.jvm.functions", "Function1", arguments);
    let continuation = |package: &str| class(package, "Continuation", vec![lower(b())]);
    let written = |suspend, arguments: usize| KotlinType {
        suspend,
        ..kt_of(
            "kotlin.Function1",
            [kt("p.A"), kt("p.B"), kt("p.C")]
                .into_iter()
                .take(arguments)
                .map(invariant)
                .collect(),
        )
    };
    let shown = |argument, ty| show_arg(db, &state_nullness(db, argument, &invariant(ty)));

    assert_eq!(
        shown(function(vec![lower(a()), b()]), written(false, 2)),
        "(p.A!) -> p.B!!"
    );
    assert_eq!(
        shown(function(vec![lower(a()), b()]), written(false, 3)),
        "kotlin.jvm.functions.Function1<? super p.A, p.B>!",
        "a signature that lost an argument stays a class"
    );
    // The compiler passes a continuation and returns `Object`.
    let lowered = |package: &str| {
        class(
            "kotlin.jvm.functions",
            "Function2",
            vec![lower(a()), lower(continuation(package)), object()],
        )
    };
    assert_eq!(
        shown(lowered("kotlin.coroutines"), written(true, 2)),
        "suspend (p.A!) -> p.B!!"
    );
    assert_eq!(
        shown(lowered("q"), written(true, 2)),
        "kotlin.jvm.functions.Function2<? super p.A, ? super q.Continuation<? super p.B>, java.lang.Object>!",
        "another class named `Continuation` is a parameter"
    );
    // Without its continuation, a suspend type reads its parts as written.
    assert_eq!(
        shown(function(vec![lower(a()), b()]), written(true, 2)),
        "suspend (p.A!) -> p.B!!"
    );
}
