// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use serde_json::json;

    use vlie_extension_starlark::args::*;

    fn schema() -> ArgSchema {
        let arg = |name, ty, default: Option<serde_json::Value>| {
            ArgDecl::new(name, ty, default.as_ref(), "One line.").unwrap()
        };
        let modes = ArgType::parse("enum", Some(vec!["fast".into(), "full".into()])).unwrap();
        ArgSchema::new(vec![
            arg("name", ArgType::String, None),
            arg("depth", ArgType::Int, Some(json!(3))),
            arg("strict", ArgType::Bool, Some(json!(false))),
            arg("mode", modes, Some(json!("fast"))),
            arg("tags", ArgType::List, Some(json!([]))),
            arg("file", ArgType::Path, Some(json!("src"))),
            arg("of", ArgType::Target, Some(json!("p.A"))),
        ])
    }

    fn pairs(given: &[(&str, &str)]) -> Vec<(String, String)> {
        given
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    /// REQ-0789: the command line's text and MCP's JSON give one value.
    #[test]
    fn text_and_json_arguments_give_the_same_values() {
        let text = schema().from_text(&pairs(&[
            ("name", "a"),
            ("depth", "-7"),
            ("strict", "true"),
            ("mode", "full"),
            ("tags", "x"),
            ("tags", "y"),
            ("file", "src/A.java"),
            ("of", "p.B#f(int)"),
        ]));
        let json = json!({
            "name": "a", "depth": -7, "strict": true, "mode": "full",
            "tags": ["x", "y"], "file": "src/A.java", "of": "p.B#f(int)",
        });
        let values = schema().from_json(json.as_object().unwrap()).unwrap();
        assert_eq!(text.unwrap(), values);
        let names: Vec<&str> = values.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            ["depth", "file", "mode", "name", "of", "strict", "tags"]
        );
    }

    #[test]
    fn a_mismatch_is_refused_on_both_surfaces() {
        for (name, text, json) in [
            ("depth", "9223372036854775808", json!("3")),
            ("strict", "yes", json!(1)),
            ("mode", "slow", json!("slow")),
            ("file", "../x", json!("/etc/passwd")),
            ("file", "a/../../x", json!("C:\\x")),
            ("of", " ", json!("")),
        ] {
            let given = [("name", "a"), (name, text)];
            let expected = |error| matches!(error, ArgError::Invalid { name: n, .. } if n == name);
            assert!(
                schema().from_text(&pairs(&given)).is_err_and(expected),
                "text: {name}={text}"
            );
            let object = json!({"name": "a", name: json});
            assert!(
                schema()
                    .from_json(object.as_object().unwrap())
                    .is_err_and(expected),
                "json: {object}"
            );
        }
        assert!(matches!(
            schema().from_text(&[]),
            Err(ArgError::Missing { name, .. }) if name == "name"
        ));
        assert!(matches!(
            schema().from_text(&pairs(&[("nmae", "a")])),
            Err(ArgError::Unknown { name, known }) if name == "nmae" && known.len() == 7
        ));
        assert_eq!(
            schema().from_text(&pairs(&[("name", "a"), ("name", "b")])),
            Err(ArgError::Repeated("name".into()))
        );
    }

    #[test]
    fn a_declaration_checks_its_name_its_line_and_its_default() {
        let declare = |name, default: Option<serde_json::Value>, line| {
            ArgDecl::new(name, ArgType::Int, default.as_ref(), line)
        };
        for name in ["", "1st", "a-b", "def", "ñ"] {
            assert!(
                matches!(declare(name, None, "x"), Err(ArgDeclError::Name(_))),
                "name: {name:?}"
            );
        }
        assert!(matches!(
            declare("a", None, "one\ntwo"),
            Err(ArgDeclError::Description(_))
        ));
        assert!(matches!(
            declare("a", Some(json!("3")), "x"),
            Err(ArgDeclError::Default { .. })
        ));
        for values in [None, Some(vec![]), Some(vec!["a".into(), "a".into()])] {
            assert_eq!(
                ArgType::parse("enum", values),
                Err(ArgTypeError::EnumValues)
            );
        }
        assert_eq!(
            ArgType::parse("int", Some(vec!["1".into()])),
            Err(ArgTypeError::StrayValues)
        );
    }

    #[test]
    fn the_schema_lists_types_defaults_and_required_arguments() {
        let schema = schema().to_json_schema();
        assert_eq!(schema["required"], json!(["name"]));
        assert_eq!(schema["additionalProperties"], json!(false));
        assert_eq!(
            schema["properties"]["mode"],
            json!({
                "type": "string", "enum": ["fast", "full"],
                "description": "One line.", "default": "fast",
            })
        );
        assert_eq!(schema["properties"]["of"]["format"], json!("target"));
    }
}

mod boundaries {
    use serde_json::{Value, json};
    use vlie_extension_starlark::args::*;

    fn required(ty: ArgType) -> ArgSchema {
        ArgSchema::new(vec![ArgDecl::new("key", ty, None, "A value.").unwrap()])
    }

    fn text(schema: &ArgSchema, value: &str) -> Result<ArgValue, ArgError> {
        schema
            .from_text(&[("key".into(), value.into())])
            .map(|mut values| values.remove(0).1)
    }

    fn json_value(schema: &ArgSchema, value: Value) -> Result<ArgValue, ArgError> {
        let object = serde_json::Map::from_iter([("key".into(), value)]);
        schema
            .from_json(&object)
            .map(|mut values| values.remove(0).1)
    }

    #[test]
    fn integer_invocations_have_exact_signed_64_bit_limits() {
        let schema = required(ArgType::Int);
        for number in [i64::MIN, -1, 0, 1, i64::MAX] {
            assert_eq!(
                text(&schema, &number.to_string()),
                Ok(ArgValue::Int(number))
            );
            assert_eq!(
                json_value(&schema, json!(number)),
                Ok(ArgValue::Int(number))
            );
        }
        for invalid in [
            "-9223372036854775809",
            "9223372036854775808",
            " 1",
            "1 ",
            "1.0",
            "",
            "0x1",
        ] {
            assert!(
                matches!(text(&schema, invalid), Err(ArgError::Invalid { name, .. }) if name == "key")
            );
        }
        for invalid in [
            json!(9223372036854775808_u64),
            json!(1.0),
            json!(true),
            json!("1"),
            json!(null),
        ] {
            assert!(
                matches!(json_value(&schema, invalid), Err(ArgError::Invalid { name, .. }) if name == "key")
            );
        }
    }

    #[test]
    fn boolean_invocations_accept_only_lowercase_text_or_json_booleans() {
        let schema = required(ArgType::Bool);
        for value in [true, false] {
            assert_eq!(text(&schema, &value.to_string()), Ok(ArgValue::Bool(value)));
            assert_eq!(json_value(&schema, json!(value)), Ok(ArgValue::Bool(value)));
        }
        for value in ["TRUE", "False", " true", "false ", "1", "0", ""] {
            assert!(matches!(
                text(&schema, value),
                Err(ArgError::Invalid { .. })
            ));
        }
        for value in [json!("true"), json!(1), json!(null)] {
            assert!(matches!(
                json_value(&schema, value),
                Err(ArgError::Invalid { .. })
            ));
        }
    }

    #[test]
    fn path_and_target_invocations_enforce_their_lexical_contracts() {
        let paths = required(ArgType::Path);
        for accepted in [".", "src/A.java", "src/with space.kt", "src/file..kt"] {
            let expected = Ok(ArgValue::Str(accepted.into()));
            assert_eq!(text(&paths, accepted), expected);
            assert_eq!(json_value(&paths, json!(accepted)), expected);
        }
        for invalid in [
            "",
            "/src/A.java",
            "../a",
            "a/../b",
            "a/..",
            "a\\b",
            "a:b",
            "a\0b",
        ] {
            assert!(matches!(
                text(&paths, invalid),
                Err(ArgError::Invalid { .. })
            ));
            assert!(matches!(
                json_value(&paths, json!(invalid)),
                Err(ArgError::Invalid { .. })
            ));
        }
        let targets = required(ArgType::Target);
        for target in ["p.C", "p.C#m(int)", "A.kt:p.fun"] {
            let expected = Ok(ArgValue::Str(target.into()));
            assert_eq!(text(&targets, target), expected);
            assert_eq!(json_value(&targets, json!(target)), expected);
        }
        for invalid in ["", " ", "\t\n", "\u{2003}"] {
            assert!(matches!(
                text(&targets, invalid),
                Err(ArgError::Invalid { .. })
            ));
            assert!(matches!(
                json_value(&targets, json!(invalid)),
                Err(ArgError::Invalid { .. })
            ));
        }
    }

    #[test]
    fn schema_deduplicates_names_and_keeps_first_declaration_in_sorted_order() {
        let declare =
            |name, ty, default| ArgDecl::new(name, ty, Some(&default), "A value.").unwrap();
        let schema = ArgSchema::new(vec![
            declare("z", ArgType::Bool, json!(true)),
            declare("a", ArgType::Int, json!(7)),
            declare("a", ArgType::String, json!("second")),
        ]);
        let args = schema.args();
        assert_eq!(args.len(), 2);
        assert_eq!(args[0].name(), "a");
        assert_eq!(args[0].ty(), &ArgType::Int);
        assert_eq!(args[0].default_value(), Some(&ArgValue::Int(7)));
        assert_eq!(args[0].description(), "A value.");
        assert_eq!(args[1].name(), "z");
        let expected = vec![
            ("a".into(), ArgValue::Int(7)),
            ("z".into(), ArgValue::Bool(true)),
        ];
        assert_eq!(schema.from_text(&[]), Ok(expected.clone()));
        assert_eq!(schema.from_json(&serde_json::Map::new()), Ok(expected));
        assert_eq!(
            schema.to_json_schema()["properties"]["a"]["default"],
            json!(7)
        );
    }

    #[test]
    fn argument_names_and_description_have_precise_limits() {
        for name in ["a", "a_9", "A", &"a".repeat(64)] {
            assert_eq!(
                ArgDecl::new(name, ArgType::String, None, "Doc.")
                    .unwrap()
                    .name(),
                name
            );
        }
        for name in ["_a", "9a", "é", "for", "load", &"a".repeat(65)] {
            assert_eq!(
                ArgDecl::new(name, ArgType::String, None, "Doc."),
                Err(ArgDeclError::Name(name.into()))
            );
        }
        for doc in ["", "  ", "a\tb", "a\rb", "a\nb", "a\0b"] {
            assert_eq!(
                ArgDecl::new("a", ArgType::String, None, doc),
                Err(ArgDeclError::Description("a".into()))
            );
        }
    }

    #[test]
    fn type_names_and_enum_values_are_case_sensitive() {
        for name in ["string", "int", "bool", "list", "path", "target"] {
            assert_eq!(ArgType::parse(name, None).unwrap().as_str(), name);
            assert_eq!(
                ArgType::parse(name, Some(vec![])),
                Err(ArgTypeError::StrayValues)
            );
        }
        assert_eq!(
            ArgType::parse("INT", None),
            Err(ArgTypeError::Unknown("INT".into()))
        );
        assert_eq!(
            ArgType::parse("enum", Some(vec!["".into()])),
            Err(ArgTypeError::EnumValues)
        );
        let schema = required(ArgType::parse("enum", Some(vec!["x".into(), "X".into()])).unwrap());
        assert_eq!(text(&schema, "x"), Ok(ArgValue::Str("x".into())));
        assert_eq!(text(&schema, "X"), Ok(ArgValue::Str("X".into())));
        assert!(matches!(text(&schema, " x"), Err(ArgError::Invalid { .. })));
    }

    #[test]
    fn list_arguments_preserve_empty_items_and_refuse_mixed_json_arrays() {
        let schema = required(ArgType::List);
        assert_eq!(
            text(&schema, ""),
            Ok(ArgValue::List(vec!["".into()].into()))
        );
        let values = schema
            .from_text(&[
                ("key".into(), "b".into()),
                ("key".into(), "".into()),
                ("key".into(), "a".into()),
            ])
            .unwrap();
        assert_eq!(
            values,
            [(
                "key".into(),
                ArgValue::List(vec!["b".into(), "".into(), "a".into()].into())
            )]
        );
        assert_eq!(
            json_value(&schema, json!([])),
            Ok(ArgValue::List(Box::new([])))
        );
        assert_eq!(
            json_value(&schema, json!(["b", "", "a"])),
            Ok(values[0].1.clone())
        );
        for invalid in [json!("a"), json!(["a", 1]), json!([null]), json!(null)] {
            assert!(matches!(
                json_value(&schema, invalid),
                Err(ArgError::Invalid { .. })
            ));
        }
        assert!(matches!(
            schema.from_text(&[]),
            Err(ArgError::Missing { .. })
        ));
    }

    #[test]
    fn text_and_json_integer_property_and_schema_defaults_agree() {
        let schema = required(ArgType::Int);
        // Deterministic generated inputs scatter set bits across the full width.
        for bit in 0..64 {
            let value = i64::MIN.rotate_right(bit);
            let expected = Ok(ArgValue::Int(value));
            assert_eq!(text(&schema, &value.to_string()), expected);
            assert_eq!(json_value(&schema, json!(value)), expected);
            let decl = ArgDecl::new("number", ArgType::Int, Some(&json!(value)), "Value.").unwrap();
            let with_default = ArgSchema::new(vec![decl]);
            assert_eq!(
                with_default.to_json_schema()["properties"]["number"]["default"],
                json!(value)
            );
        }
    }
}
