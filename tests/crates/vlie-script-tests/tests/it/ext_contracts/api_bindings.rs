// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::collections::BTreeSet;

    use starlark::docs::{DocItem, DocMember, DocParam};
    use starlark::environment::{GlobalsBuilder, Methods, MethodsStatic};
    use starlark::typing::Ty;

    use vlie_script_api::{Method, Pass, TYPES, Type};

    /// Name, type where the binding has one, default and how it is given.
    type Signature = Vec<(String, Option<String>, Option<String>, Pass)>;

    fn declared(method: &Method) -> (String, Signature) {
        let params = method.params.iter().map(|p| {
            // The host unpacks these itself, so the binding has no type for
            // them; `a_parameter_takes_its_declared_type` calls each.
            let checked = match p.ty {
                "any" | "Location | tuple" | "Diagnostic" => None,
                "list[str]" => Some("list[str] | tuple[str, ...]"),
                "list[dict]" => Some("list | tuple"),
                "Declaration" => Some("declaration"),
                other => Some(other),
            };
            let default = p.default.map(str::to_owned);
            (
                p.name.to_owned(),
                checked.map(str::to_owned),
                default,
                p.passed,
            )
        });
        (method.name.to_owned(), params.collect())
    }

    fn bound(name: &str, member: &DocMember) -> Option<(String, Signature)> {
        let DocMember::Function(function) = member else {
            return None;
        };
        let params = &function.params;
        let param = |p: &DocParam, passed| {
            let ty = p.typ.to_string();
            let checked = (ty != "typing.Any").then_some(ty);
            (p.name.clone(), checked, p.default_value.clone(), passed)
        };
        let found = params
            .pos_only
            .iter()
            .map(|p| param(p, Pass::Positional))
            .chain(params.pos_or_named.iter().map(|p| param(p, Pass::Either)))
            .chain(params.named_only.iter().map(|p| param(p, Pass::Named)));
        Some((name.to_owned(), found.collect()))
    }

    fn check(ty: &Type, members: impl IntoIterator<Item = (String, DocMember)>) {
        let found: BTreeSet<(String, Signature)> = members
            .into_iter()
            .filter_map(|(name, member)| bound(&name, &member))
            .collect();
        let listed: BTreeSet<(String, Signature)> = ty.methods.iter().map(declared).collect();
        assert_eq!(found, listed, "{}", ty.name);
    }

    fn methods(methods: &'static Methods) -> Vec<(String, DocMember)> {
        methods
            .documentation(Ty::any())
            .members
            .into_iter()
            .collect()
    }

    fn globals(builder: GlobalsBuilder) -> Vec<(String, DocMember)> {
        let module = builder.build().documentation();
        let members = module.members.into_iter();
        members
            .filter_map(|(name, item)| match item {
                DocItem::Member(member) => Some((name, member)),
                _ => None,
            })
            .collect()
    }

    /// A binding with no declaration, or one that says another signature,
    /// has no description, types or example a script could read.
    #[test]
    fn every_binding_is_declared_with_its_signature() {
        static WORKSPACE: MethodsStatic =
            MethodsStatic::new("workspace", vlie_script::workspace::workspace_methods);
        static FILE: MethodsStatic = MethodsStatic::new("file", vlie_script::file::file_methods);
        static DECLARATION: MethodsStatic = MethodsStatic::new(
            "declaration",
            vlie_script::declaration::methods::declaration_methods,
        );
        check(
            &vlie_script_api::descriptors::workspace::WORKSPACE,
            methods(WORKSPACE.methods()),
        );
        check(
            &vlie_script_api::descriptors::file::FILE,
            methods(FILE.methods()),
        );
        static EDITS: MethodsStatic = MethodsStatic::new("edits", vlie_script::edits::edit_methods);
        check(
            &vlie_script_api::descriptors::edits::EDITS,
            methods(EDITS.methods()),
        );
        static TX: MethodsStatic = MethodsStatic::new("tx", vlie_script::edits::tx::tx_methods);
        check(
            &vlie_script_api::descriptors::transaction::TX,
            methods(TX.methods()),
        );
        check(
            &vlie_script_api::descriptors::declaration::DECLARATION,
            methods(DECLARATION.methods()),
        );
        let global = GlobalsBuilder::new()
            .with(vlie_script::workspace::globals)
            .with(vlie_script::api::globals);
        check(
            &vlie_script_api::descriptors::workspace::GLOBAL,
            globals(global),
        );
        let arg = GlobalsBuilder::new().with(vlie_script::arguments::arg_types);
        check(&vlie_script_api::descriptors::arguments::ARG, globals(arg));
    }

    /// Each declaration says all a level of `api` shows of it.
    #[test]
    fn every_declaration_is_complete() {
        for ty in TYPES {
            assert!(!ty.doc.is_empty(), "{}", ty.name);
            let is_area = ty.name == vlie_script_api::GLOBAL_AREA || ty.name == "arg";
            assert!(is_area || !ty.example.is_empty(), "{}", ty.name);
            for field in ty.fields {
                assert!(!field.doc.is_empty(), "{}.{}", ty.name, field.name);
                assert!(!field.ty.is_empty(), "{}.{}", ty.name, field.name);
            }
            for method in ty.methods {
                let at = format!("{}.{}", ty.name, method.name);
                assert!(!method.doc.is_empty(), "{at}");
                assert!(!method.returns.is_empty(), "{at}");
                assert!(!method.limits.is_empty(), "{at}");
                assert!(!method.example.is_empty(), "{at}");
                for param in method.params {
                    assert!(!param.doc.is_empty(), "{at}({})", param.name);
                    assert!(!param.ty.is_empty(), "{at}({})", param.name);
                }
            }
        }
    }
}
