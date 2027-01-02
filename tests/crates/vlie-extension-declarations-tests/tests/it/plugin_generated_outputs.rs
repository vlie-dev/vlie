// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Properties of plugin outputs over generated members: what a plugin gives
//! is what the next reader of the class sees, and a merge keeps one of each.

use smol_str::{SmolStr, format_smolstr};
use vlie_extension_abi::{self as api, AnnotationValue, Member, Nullness, Type, WildcardBound};
use vlie_item_tree::item_tree::{ClassItem, MemberItem};

use crate::support::*;

const NULLNESS: [Nullness; 3] = [Nullness::Unknown, Nullness::Nullable, Nullness::NotNull];

/// A type of at most `depth` levels, of every form Java has.
fn any_type(draw: &mut Draw, depth: usize) -> Type {
    let forms = if depth == 0 { 3 } else { 6 };
    match draw.below(forms) {
        0 => Type::Primitive(draw.one_of(api::PRIMITIVES).into()),
        1 => Type::Other,
        2 => Type::Class {
            name: draw.one_of(&["T", "String", "a.b.C", "Outer.Inner"]).into(),
            args: Vec::new(),
            nullable: draw.one_of(&NULLNESS),
        },
        3 => Type::Class {
            name: draw.one_of(&["List", "java.util.Map"]).into(),
            args: draw.list(3, |draw| any_type(draw, depth - 1)),
            nullable: draw.one_of(&NULLNESS),
        },
        4 => Type::Array {
            element: Box::new(any_type(draw, depth - 1)),
            nullable: draw.one_of(&NULLNESS),
        },
        _ => Type::Wildcard {
            bound: draw.flag().then(|| {
                let direction = draw.one_of(&[WildcardBound::Extends, WildcardBound::Super]);
                (direction, Box::new(any_type(draw, depth - 1)))
            }),
        },
    }
}

fn any_value(draw: &mut Draw, depth: usize) -> AnnotationValue {
    match draw.below(if depth == 0 { 5 } else { 7 }) {
        0 => AnnotationValue::Bool(draw.flag()),
        1 => AnnotationValue::Str(draw.one_of(&["", "text", "\"quoted\""]).into()),
        2 => AnnotationValue::EnumConstant(draw.one_of(&["LOW", "HIGH"]).into()),
        3 => AnnotationValue::Class(ty(draw.one_of(&["String", "a.b.C"]))),
        4 => AnnotationValue::Other,
        5 => AnnotationValue::List(draw.list(3, |draw| any_value(draw, depth - 1))),
        _ => AnnotationValue::Annotation(Box::new(any_annotation(draw, depth - 1))),
    }
}

/// An annotation by its qualified name, which is then its own meaning.
fn any_annotation(draw: &mut Draw, depth: usize) -> api::AnnotationDecl {
    let name: SmolStr = draw.one_of(&["q.A", "q.r.B"]).into();
    let keys = ["value", "other", "third"];
    let count = draw.below(keys.len() + 1);
    api::AnnotationDecl {
        qualified_name: Some(name.clone()),
        name,
        values: keys[..count]
            .iter()
            .map(|&key| (key.into(), any_value(draw, depth)))
            .collect(),
    }
}

fn any_annotations(draw: &mut Draw) -> Vec<api::AnnotationDecl> {
    draw.list(2, |draw| any_annotation(draw, 2))
}

fn any_params(draw: &mut Draw) -> Vec<api::ParamOut> {
    let mut params = draw.list(3, |draw| api::ParamOut {
        name: SmolStr::default(),
        ty: any_type(draw, 3),
        annotations: any_annotations(draw),
    });
    for (at, param) in params.iter_mut().enumerate() {
        param.name = format_smolstr!("a{at}");
    }
    params
}

fn any_access(draw: &mut Draw) -> api::Access {
    draw.one_of(&[
        api::Access::Public,
        api::Access::Protected,
        api::Access::Package,
        api::Access::Private,
    ])
}

fn any_method(draw: &mut Draw) -> api::MethodOut {
    let form = draw.below(4);
    api::MethodOut {
        name: "made".into(),
        returns: any_type(draw, 3),
        params: any_params(draw),
        access: any_access(draw),
        is_static: form == 1,
        is_final: form == 2,
        is_abstract: form == 3,
        type_params: draw.list(2, |draw| {
            type_param(
                draw.one_of(&["A", "B"]),
                &draw.list(2, |draw| any_type(draw, 2)),
            )
        }),
        annotations: any_annotations(draw),
        cause: None,
    }
}

fn read_params(params: &[api::ParamDecl]) -> Vec<api::ParamOut> {
    params
        .iter()
        .map(|param| api::ParamOut {
            name: param.name.clone(),
            ty: param.ty.clone(),
            annotations: param.annotations.clone(),
        })
        .collect()
}

/// A method, constructor or field a plugin made is read back as it was given,
/// with every type, annotation and modifier.
#[test]
fn a_reader_sees_the_members_a_plugin_gave() {
    for seed in 0..120 {
        let draw = &mut Draw(seed);
        let given = any_method(draw);
        let built = api::ConstructorOut {
            params: any_params(draw),
            access: any_access(draw),
            annotations: any_annotations(draw),
            ..constructor(&[])
        };
        let kept = api::FieldOut {
            access: any_access(draw),
            is_static: draw.flag(),
            is_final: draw.flag(),
            annotations: any_annotations(draw),
            ..field("kept", any_type(draw, 3))
        };
        let run = plugins(
            "@p.Gen abstract class C {}",
            [members([
                Member::Method(given.clone()),
                Member::Constructor(built.clone()),
                Member::Field(kept.clone()),
            ])],
        );
        assert_eq!(run.failures(), [""; 0], "seed {seed}");
        let class = source_class(&run.db, run.file.file_id(run.db.db()), "", "C");

        let [method] = &class.methods[..] else {
            panic!("seed {seed}: one method, not {:?}", class.methods);
        };
        let has = |name: &str| method.modifiers.iter().any(|modifier| modifier == name);
        let read = api::MethodOut {
            name: method.name.clone(),
            returns: method.returns.clone().expect("a return type"),
            params: read_params(&method.params),
            access: method.access,
            is_static: has("static"),
            is_final: has("final"),
            is_abstract: has("abstract"),
            type_params: method.type_params.clone(),
            annotations: method.annotations.clone(),
            cause: None,
        };
        assert_eq!(read, given, "seed {seed}");

        let [constructor] = &class.constructors[..] else {
            panic!("seed {seed}: one constructor, not {:?}", class.constructors);
        };
        assert_eq!(
            (
                read_params(&constructor.params),
                constructor.access,
                &constructor.annotations
            ),
            (built.params, built.access, &built.annotations),
            "seed {seed}"
        );

        let [field] = &class.fields[..] else {
            panic!("seed {seed}: one field, not {:?}", class.fields);
        };
        let has = |name: &str| field.modifiers.iter().any(|modifier| modifier == name);
        assert_eq!(
            (&field.ty, field.access, has("static"), has("final")),
            (&kept.ty, kept.access, kept.is_static, kept.is_final),
            "seed {seed}"
        );
        assert_eq!(field.annotations, kept.annotations, "seed {seed}");
    }
}

/// A member of the merge model. Two of one [`Entry::key`] can't be in one
/// class.
#[derive(Clone, Debug)]
enum Entry {
    Field(usize),
    /// A method, by the index of its parameter in [`PARAMS`].
    Method(usize, usize),
    Constructor(usize),
    Class(usize, Vec<Entry>),
}

/// Each parameter list, and its erasure.
const PARAMS: [(&str, &str); 6] = [
    ("", ""),
    ("int", "int"),
    ("Box<String>", "Box"),
    ("Box<Integer>", "Box"),
    ("String", "String"),
    ("java.lang.String", "String"),
];

impl Entry {
    fn key(&self) -> String {
        match self {
            Entry::Field(name) => format!("f{name}"),
            Entry::Method(name, param) => format!("m{name}({})", PARAMS[*param].1),
            Entry::Constructor(param) => format!("new({})", PARAMS[*param].1),
            Entry::Class(name, _) => format!("N{name}"),
        }
    }

    fn param(index: usize) -> Vec<Type> {
        match PARAMS[index].0 {
            "" => Vec::new(),
            "int" => vec![prim("int")],
            "Box<String>" => vec![generic("Box", &[ty("String")])],
            "Box<Integer>" => vec![generic("Box", &[ty("Integer")])],
            other => vec![ty(other)],
        }
    }

    fn source(&self, class: &str) -> String {
        let param = |index: usize| match PARAMS[index].0 {
            "" => String::new(),
            written => format!("{written} a0"),
        };
        match self {
            Entry::Field(name) => format!("int f{name}; "),
            Entry::Method(name, index) => format!("void m{name}({}) {{}} ", param(*index)),
            Entry::Constructor(index) => format!("{class}({}) {{}} ", param(*index)),
            Entry::Class(name, entries) => source(&format!("N{name}"), entries),
        }
    }

    fn output(&self) -> Member {
        match self {
            Entry::Field(name) => Member::Field(field(&format!("f{name}"), prim("int"))),
            Entry::Method(name, index) => {
                Member::Method(method(&format!("m{name}"), &Self::param(*index)))
            }
            Entry::Constructor(index) => Member::Constructor(constructor(&Self::param(*index))),
            Entry::Class(name, entries) => Member::NestedClass(nested(
                &format!("N{name}"),
                entries.iter().map(Entry::output).collect(),
            )),
        }
    }
}

fn source(name: &str, entries: &[Entry]) -> String {
    let members: String = entries.iter().map(|entry| entry.source(name)).collect();
    format!("static class {name} {{ {members}}} ")
}

/// Members no two of which clash, as javac takes them.
fn any_entries(draw: &mut Draw, depth: usize) -> Vec<Entry> {
    let mut entries = Vec::new();
    for _ in 0..draw.below(6) {
        let entry = match draw.below(if depth == 0 { 3 } else { 4 }) {
            0 => Entry::Field(draw.below(3)),
            1 => Entry::Method(draw.below(2), draw.below(PARAMS.len())),
            2 => Entry::Constructor(draw.below(PARAMS.len())),
            _ => Entry::Class(draw.below(2), any_entries(draw, depth - 1)),
        };
        merge(&mut entries, std::slice::from_ref(&entry));
    }
    entries
}

/// The model of a merge: a member of a new key is appended, and a class of a
/// known one takes the members of the other.
fn merge(class: &mut Vec<Entry>, added: &[Entry]) {
    for entry in added {
        let known = class.iter_mut().find(|known| known.key() == entry.key());
        match (known, entry) {
            (None, entry) => class.push(entry.clone()),
            (Some(Entry::Class(_, members)), Entry::Class(_, more)) => merge(members, more),
            (Some(_), _) => {}
        }
    }
}

/// The member names of `class` with their parameters, a class's in braces.
fn outline(class: &ClassItem) -> Vec<String> {
    class
        .members
        .iter()
        .map(|member| match member {
            MemberItem::Nested(nested) => format!("{}{:?}", class_name(nested), outline(nested)),
            MemberItem::Field(field) => field.name.to_string(),
            MemberItem::Method(method) => {
                let params: Vec<_> = method
                    .params
                    .iter()
                    .map(|p| type_text(&p.type_ref))
                    .collect();
                format!("{}({})", method.name, params.join(""))
            }
            MemberItem::Constructor(constructor) => {
                let params = constructor.params.iter().map(|p| type_text(&p.type_ref));
                format!("new({})", params.collect::<String>())
            }
            other => panic!("no such member is generated: {other:?}"),
        })
        .collect()
}

fn class_name(class: &ClassItem) -> &str {
    class.name.as_ref().map_or("", |name| name.as_str())
}

/// [`outline`] of the model.
fn expected(entries: &[Entry]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| match entry {
            Entry::Field(name) => format!("f{name}"),
            Entry::Method(name, param) => format!("m{name}({})", PARAMS[*param].0),
            Entry::Constructor(param) => format!("new({})", PARAMS[*param].0),
            Entry::Class(name, entries) => format!("N{name}{:?}", expected(entries)),
        })
        .collect()
}

/// Whatever two plugins add to a nested class the source declares, each
/// member is there once, the source's own first and each where its first
/// writer put it.
#[test]
fn a_merged_class_has_one_member_of_each_signature() {
    for seed in 0..120 {
        let draw = &mut Draw(seed);
        let declared = any_entries(draw, 2);
        let outputs = [any_entries(draw, 2), any_entries(draw, 2)];
        let text = format!("@p.Gen class C {{ {}}}", source("N", &declared));
        let run = plugins(
            &text,
            outputs.clone().map(|entries| {
                members([Member::NestedClass(nested(
                    "N",
                    entries.iter().map(Entry::output).collect(),
                ))])
            }),
        );
        assert_eq!(run.failures(), [""; 0], "seed {seed}");
        let mut model = declared;
        for added in &outputs {
            merge(&mut model, added);
        }
        assert_eq!(
            outline(run.class("C.N")),
            expected(&model),
            "seed {seed}: {text} with {outputs:?}"
        );
    }
}
