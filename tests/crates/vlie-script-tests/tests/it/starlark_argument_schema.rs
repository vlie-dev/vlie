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
