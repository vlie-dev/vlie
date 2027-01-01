// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use std::collections::BTreeMap;
    use serde_json::json;
    use vlie_fixtures::inferred_types::*;

    // A compact snapshot is the public boundary of the type token grammar.
    fn snapshot_with_type(text: &str) -> Result<TypeSnapshot, String> {
        let source = json!({
            "schema": TYPE_SCHEMA,
            "compilers": {"javac": "27.0.1.1"},
            "source_hash": "hash",
            "files": ["A.java"],
            "records": [["2:3-10", "e", text]],
        });
        TypeSnapshot::from_compact_json(&serde_json::to_vec(&source).unwrap())
    }

    fn parse_type(text: &str) -> Result<SemanticType, String> {
        Ok(snapshot_with_type(text)?.records.remove(0).ty)
    }

    fn type_text(ty: &SemanticType) -> String {
        let mut snapshot = snapshot_with_type("java.lang.String").unwrap();
        snapshot.records[0].ty = ty.clone();
        let data = snapshot.to_compact_json().unwrap();
        let value: serde_json::Value = serde_json::from_slice(&data).unwrap();
        value["records"][0][2].as_str().unwrap().to_owned()
    }

    #[test]
    fn type_records_compact_type_shapes_round_trip() {
        let t = SemanticType::new(
            SemanticShape::TypeParameter { name: "T".into() },
            TypeNullability::Unknown,
        );
        let nominal = SemanticType::new(
            SemanticShape::Nominal {
                name: "pkg.Outer.Inner".into(),
                arguments: vec![
                    SemanticArgument {
                        variance: TypeVariance::Invariant,
                        ty: Some(t.clone()),
                    },
                    SemanticArgument {
                        variance: TypeVariance::Out,
                        ty: Some(t.clone()),
                    },
                    SemanticArgument {
                        variance: TypeVariance::In,
                        ty: Some(t.clone()),
                    },
                    SemanticArgument {
                        variance: TypeVariance::Star,
                        ty: None,
                    },
                ],
                outer: Some(Box::new(SemanticType::new(
                    SemanticShape::Nominal {
                        name: "pkg.Outer".into(),
                        arguments: Vec::new(),
                        outer: None,
                    },
                    TypeNullability::NotNull,
                ))),
            },
            TypeNullability::Nullable,
        );
        assert_eq!(
            parse_type("pkg.Outer.Inner<'T,+'T,-'T,*>{pkg.Outer!}?").unwrap(),
            nominal
        );
        let shapes = vec![
            nominal,
            SemanticType::new(
                SemanticShape::Primitive { name: "int".into() },
                TypeNullability::NotNull,
            ),
            SemanticType::new(SemanticShape::Void, TypeNullability::NotNull),
            SemanticType::new(SemanticShape::Bottom, TypeNullability::Nullable),
            SemanticType::new(SemanticShape::Error, TypeNullability::NotNull),
            SemanticType::new(SemanticShape::CaptureRef, TypeNullability::Unknown),
            SemanticType::new(
                SemanticShape::Array {
                    element: Box::new(t.clone()),
                },
                TypeNullability::Nullable,
            ),
            SemanticType::new(
                SemanticShape::Function {
                    parameters: vec![t.clone()],
                    result: Box::new(t.clone()),
                    receiver: Some(Box::new(t.clone())),
                    suspend: true,
                },
                TypeNullability::NotNull,
            ),
            SemanticType::new(
                SemanticShape::Function {
                    parameters: Vec::new(),
                    result: Box::new(t.clone()),
                    receiver: None,
                    suspend: false,
                },
                TypeNullability::Unknown,
            ),
            SemanticType::new(
                SemanticShape::Intersection {
                    types: vec![t.clone()],
                },
                TypeNullability::NotNull,
            ),
            SemanticType::new(
                SemanticShape::Union {
                    types: vec![t.clone()],
                },
                TypeNullability::Unknown,
            ),
            SemanticType::new(
                SemanticShape::Flexible {
                    lower: Box::new(t.clone()),
                    upper: Box::new(SemanticType {
                        nullability: TypeNullability::Nullable,
                        ..t.clone()
                    }),
                },
                TypeNullability::Unknown,
            ),
            SemanticType::new(
                SemanticShape::Captured {
                    lower: None,
                    upper: Box::new(t.clone()),
                },
                TypeNullability::Unknown,
            ),
            SemanticType::new(
                SemanticShape::Captured {
                    lower: Some(Box::new(t.clone())),
                    upper: Box::new(t.clone()),
                },
                TypeNullability::Nullable,
            ),
            SemanticType::new(
                SemanticShape::Anonymous {
                    types: vec![t.clone()],
                },
                TypeNullability::NotNull,
            ),
            SemanticType::new(
                SemanticShape::Tuple {
                    types: vec![t.clone(), t.clone()],
                },
                TypeNullability::Unknown,
            ),
            SemanticType::new(
                SemanticShape::Nominal {
                    name: "<local>.`类\\Name".into(),
                    arguments: Vec::new(),
                    outer: None,
                },
                TypeNullability::NotNull,
            ),
            t,
        ];
        for ty in shapes {
            let text = type_text(&ty);
            assert_eq!(parse_type(&text).unwrap(), ty, "{text}");
        }
        let deep = format!(":int{}", "[]".repeat(256));
        assert_eq!(type_text(&parse_type(&deep).unwrap()), deep);
        for invalid in [
            "T<>",
            "T<*int>",
            "f(;T)",
            ":int!",
            "T??",
            "`unclosed",
            "T{T",
            "x(,T)",
        ] {
            assert!(parse_type(invalid).is_err(), "accepted {invalid}");
        }
    }

    fn sample() -> TypeSnapshot {
        let range = TypeSourceRange {
            file: "A.java".into(),
            start: TypePosition { line: 2, column: 3 },
            end: TypePosition {
                line: 2,
                column: 10,
            },
        };
        let mut snapshot = TypeSnapshot::new(
            BTreeMap::from([("javac".into(), "27.0.1.1".into())]),
            "hash".into(),
            vec![TypeRecord {
                range: range.clone(),
                role: TypeRole::Expression,
                ty: parse_type("java.lang.String").unwrap(),
            }],
        );
        snapshot.capture_notes =
            BTreeMap::from([("javac".into(), vec!["attribution note\ncontinued".into()])]);
        snapshot.known_differences.push(KnownTypeDifference {
            difference: TypeDifference {
                range,
                role: TypeRole::Expression,
                compiler: vec![parse_type("java.lang.String").unwrap()],
                vlie: vec![parse_type("java.lang.Object").unwrap()],
            },
            reason: "different contextual result".into(),
            issue: 99,
        });
        snapshot
    }

    #[test]
    fn type_records_compact_snapshot_exact_and_legacy_migration() {
        let mut snapshot = sample();
        let compact = snapshot.to_compact_json().unwrap();
        let text = std::str::from_utf8(&compact).unwrap();
        assert_eq!(text.matches("A.java").count(), 1);
        assert!(
            text.lines()
                .any(|line| line == r#"["2:3-10","e","java.lang.String"]"#)
        );
        assert_eq!(TypeSnapshot::from_compact_json(&compact).unwrap(), snapshot);
        snapshot.records.push(TypeRecord {
            range: TypeSourceRange {
                file: "B.kt".into(),
                start: TypePosition { line: 3, column: 1 },
                end: TypePosition { line: 4, column: 2 },
            },
            role: TypeRole::Expected,
            ty: parse_type("kotlin.Int!").unwrap(),
        });
        let multi = snapshot.to_compact_json().unwrap();
        assert!(
            std::str::from_utf8(&multi)
                .unwrap()
                .lines()
                .any(|line| line == r#"[1,"3:1-4:2","x","kotlin.Int!"]"#)
        );
        assert_eq!(TypeSnapshot::from_compact_json(&multi).unwrap(), snapshot);
        let mut legacy = snapshot.clone();
        legacy.schema = 1;
        let legacy = serde_json::to_vec(&legacy).unwrap();
        assert!(TypeSnapshot::from_compact_json(&legacy).is_err());
        assert!(TypeSnapshot::from_legacy_json(&multi).is_err());
        assert_eq!(TypeSnapshot::from_legacy_json(&legacy).unwrap(), snapshot);
        assert_eq!(
            TypeSnapshot::from_compact_json(&multi)
                .unwrap()
                .to_compact_json()
                .unwrap(),
            multi
        );
        snapshot.known_differences.clear();
        snapshot.capture_notes.clear();
        let empty = snapshot.to_compact_json().unwrap();
        let text = std::str::from_utf8(&empty).unwrap();
        assert!(!text.contains("known_differences") && !text.contains("capture_notes"));
        assert_eq!(TypeSnapshot::from_compact_json(&empty).unwrap(), snapshot);
    }

    #[test]
    fn type_records_compact_rejects_malformed_rows_and_known_differences() {
        let compact = sample().to_compact_json().unwrap();
        let text = std::str::from_utf8(&compact).unwrap();
        for invalid in [
            text.replace("2:3-10", "2:0-10"),
            text.replace("2:3-10", "2:10-3"),
            text.replace("\"e\"", "\"bad\""),
            text.replace("java.lang.String", "java.lang.String<*>?garbage"),
            text.replace("\"schema\":2", "\"schema\":1"),
            text.replace(
                "\"files\":[\"A.java\"]",
                "\"files\":[\"A.java\",\"B.java\"]",
            ),
            text.replace("different contextual result", ""),
            text.replace(",99,", ",0,"),
            text.replace("java.lang.Object", "java.lang.String"),
        ] {
            assert!(
                TypeSnapshot::from_compact_json(invalid.as_bytes()).is_err(),
                "accepted {invalid}"
            );
        }
    }
}
