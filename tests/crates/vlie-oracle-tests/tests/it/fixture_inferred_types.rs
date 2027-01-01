// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use std::collections::BTreeMap;
    use vlie_fixtures::inferred_types::*;

    #[test]
    fn type_records_decode_deep_attributed_array() {
        let mut json =
            String::from(r#"{"kind":"primitive","name":"int","nullability":"not_null"}"#);
        for _ in 0..256 {
            json = format!(r#"{{"kind":"array","element":{json},"nullability":"unknown"}}"#);
        }
        let ty: SemanticType = decode_type_json(json.as_bytes()).expect("deep attributed array");
        let mut element = &ty;
        for _ in 0..256 {
            let SemanticShape::Array {
                element: array_element,
            } = &element.shape
            else {
                panic!("expected one array dimension");
            };
            element = array_element;
        }
        assert!(matches!(&element.shape, SemanticShape::Primitive { name } if name == "int"));
        let malformed = "[".repeat(513) + &"]".repeat(513);
        assert!(decode_type_json::<serde_json::Value>(malformed.as_bytes()).is_err());
    }

    fn record(name: &str, column: u32) -> TypeRecord {
        TypeRecord {
            range: TypeSourceRange {
                file: "Example.kt".into(),
                start: TypePosition { line: 2, column },
                end: TypePosition {
                    line: 2,
                    column: column + 1,
                },
            },
            role: TypeRole::Expression,
            ty: SemanticType::new(
                SemanticShape::Nominal {
                    name: name.into(),
                    arguments: Vec::new(),
                    outer: None,
                },
                TypeNullability::NotNull,
            ),
        }
    }

    #[test]
    fn type_records_compare_mismatches_and_both_missing_sides() {
        let compiler = [
            record("kotlin.Int", 1),
            record("kotlin.String", 3),
            record("kotlin.Int", 5),
        ];
        let vlie = [
            record("kotlin.Int", 1),
            record("kotlin.Boolean", 3),
            record("kotlin.Int", 7),
        ];
        let result = compare_types(&compiler, &vlie);
        assert_eq!(
            (result.compared, result.equal, result.differences.len()),
            (4, 1, 3)
        );
        let difference = result.differences[0].to_string();
        assert!(
            difference.contains("Example.kt:2:3")
                && difference.contains("kotlin.String")
                && difference.contains("kotlin.Boolean")
        );
        assert!(result.differences[1].vlie.is_empty());
        assert!(result.differences[2].compiler.is_empty());
    }

    #[test]
    fn type_records_normalize_intersections_but_preserve_projections() {
        let a = record("example.A", 1).ty;
        let b = record("example.B", 1).ty;
        let left = SemanticType::new(
            SemanticShape::Intersection {
                types: vec![a.clone(), b.clone(), a],
            },
            TypeNullability::NotNull,
        );
        let right = SemanticType::new(
            SemanticShape::Intersection {
                types: vec![b, record("example.A", 1).ty],
            },
            TypeNullability::NotNull,
        );
        assert_eq!(left.clone().normalize(), right.normalize());
        let projected = |variance| {
            SemanticType::new(
                SemanticShape::Nominal {
                    name: "example.Box".into(),
                    arguments: vec![SemanticArgument {
                        variance,
                        ty: Some(left.clone()),
                    }],
                    outer: None,
                },
                TypeNullability::NotNull,
            )
            .normalize()
        };
        assert_ne!(projected(TypeVariance::In), projected(TypeVariance::Out));
        assert_ne!(
            projected(TypeVariance::Out),
            projected(TypeVariance::Invariant)
        );
    }

    #[test]
    fn type_records_hash_stales_on_header_insertion_but_not_verdict_replacement() {
        let source = b"//! verdict: javac 27.0.1.1 accept h=x\nclass A {}\n";
        let shifted = b"//! expect: none\n//! verdict: javac 27.0.1.1 accept h=x\nclass A {}\n";
        let renewed = b"//! verdict: javac 27.0.1.1 accept h=abcdef\nclass A {}\n";
        assert_eq!(
            vlie_fixtures::fixture_source_hash(source),
            vlie_fixtures::fixture_source_hash(shifted)
        );
        assert_ne!(fixture_type_hash(source), fixture_type_hash(shifted));
        assert_eq!(fixture_type_hash(source), fixture_type_hash(renewed));
    }

    #[test]
    fn type_records_stale_and_resolved_differences_fail() {
        let compilers = BTreeMap::from([("kotlinc".into(), "2.5.0".into())]);
        let compiler = vec![record("kotlin.Int", 2)];
        let vlie = vec![record("kotlin.String", 2)];
        let mut snapshot = TypeSnapshot::new(compilers.clone(), "hash".into(), compiler.clone());
        assert!(snapshot.validate(&compilers, "other").is_err());
        assert!(snapshot.validate(&BTreeMap::new(), "hash").is_err());
        assert!(snapshot.validate(&compilers, "hash").is_ok());
        let comparison = compare_types(&compiler, &vlie);
        snapshot.known_differences.push(KnownTypeDifference {
            difference: comparison.differences[0].clone(),
            reason: "inference defect".into(),
            issue: 3698,
        });
        assert!(snapshot.disagreements(&vlie).is_empty());
        assert!(snapshot.disagreements(&compiler)[0].contains("no longer exists"));
    }

    #[test]
    fn type_records_use_utf16_columns_even_after_supplementary_characters() {
        let source = "a𐀀b\r\nc\rd";
        let coordinates = TypeCoordinates::new(source);
        let b = source.find('b').expect("b");
        assert_eq!(
            coordinates.byte_position(b),
            Some(TypePosition { line: 1, column: 4 })
        );
        assert_eq!(coordinates.utf16_position(3), coordinates.byte_position(b));
        let c = source.find('c').expect("c");
        assert_eq!(
            coordinates.byte_position(c),
            Some(TypePosition { line: 2, column: 1 })
        );
        assert_eq!(coordinates.utf16_position(6), coordinates.byte_position(c));
        let d = source.find('d').expect("d");
        assert_eq!(
            coordinates.byte_position(d),
            Some(TypePosition { line: 3, column: 1 })
        );
        assert_eq!(coordinates.utf16_position(8), coordinates.byte_position(d));
    }
}
