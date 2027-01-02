// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for `signature/options.rs`: `AccessModifier`,
//! `SideEffectPolicy`, `option_specs`, `ChangeSignature::options`,
//! `ChangeSignatureOptions::from_answers` / `to_answers` round-trips,
//! parameter-list parsing, default-expression separators, delegate toggle,
//! malformed option refusals, and no-op refusal.

use std::collections::BTreeMap;
use std::str::FromStr;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_formatter::FormatOptions;
use vlie_ide_change_signature::refactor_signature::options::{
    AccessModifier, CurrentParam, CurrentSignature, ParameterChange, SideEffectPolicy,
};
use vlie_ide_change_signature::refactor_signature::{
    ChangeSignature, ChangeSignatureOptions, OPT_ACCESS, OPT_KEEP_DELEGATING_OVERLOAD,
    OPT_KEEP_SIDE_EFFECTS, OPT_NAME, OPT_PARAMETERS, OPT_RETURN_TYPE, OPT_THROWS, option_specs,
};
use vlie_ide_edit::code_action_api::{CodeActionData, CodeActionProvider, OptionKind, Refusal};
use vlie_ide_edit::transaction::{TransactionError, apply};
use vlie_ide_symbol_queries::navigation::symbol_at;

use super::{
    apply_answers, assert_changes, assert_refuses, compute_action_with_options, find_symbol,
    workspace,
};

fn sample_method_sig() -> CurrentSignature {
    CurrentSignature {
        is_constructor: false,
        name: "compute".into(),
        return_type: Some("int".into()),
        access: AccessModifier::Protected,
        params: vec![
            CurrentParam {
                ty: "int".into(),
                name: "a".into(),
                is_vararg: false,
            },
            CurrentParam {
                ty: "String".into(),
                name: "tags".into(),
                is_vararg: true,
            },
        ],
        throws: vec!["IOException".into()],
    }
}

fn sample_ctor_sig() -> CurrentSignature {
    CurrentSignature {
        is_constructor: true,
        name: "Box".into(),
        return_type: None,
        access: AccessModifier::Public,
        params: vec![CurrentParam {
            ty: "int".into(),
            name: "seed".into(),
            is_vararg: false,
        }],
        throws: Vec::new(),
    }
}

fn answers_map(pairs: &[(&str, &str)]) -> BTreeMap<SmolStr, SmolStr> {
    pairs
        .iter()
        .map(|(k, v)| (SmolStr::new(k), SmolStr::new(v)))
        .collect()
}

#[test]
fn access_modifier_from_str_accepts_all_spellings_and_rejects_unknown() {
    assert_eq!(
        AccessModifier::from_str("public"),
        Ok(AccessModifier::Public)
    );
    assert_eq!(
        AccessModifier::from_str(" protected "),
        Ok(AccessModifier::Protected)
    );
    assert_eq!(
        AccessModifier::from_str("package"),
        Ok(AccessModifier::Package)
    );
    assert_eq!(
        AccessModifier::from_str("package-private"),
        Ok(AccessModifier::Package)
    );
    assert_eq!(AccessModifier::from_str(""), Ok(AccessModifier::Package));
    assert_eq!(AccessModifier::from_str("   "), Ok(AccessModifier::Package));
    assert_eq!(
        AccessModifier::from_str("private"),
        Ok(AccessModifier::Private)
    );

    for bad in ["internal", "default", "friend", "PUBLIC"] {
        assert_eq!(
            AccessModifier::from_str(bad),
            Err(Refusal::InvalidOption(
                format!("unknown access modifier `{bad}`").into()
            ))
        );
    }
}

#[test]
fn side_effect_policy_from_str_accepts_all_spellings_and_rejects_unknown() {
    assert_eq!(
        SideEffectPolicy::from_str("true"),
        Ok(SideEffectPolicy::KeepAsStatement)
    );
    assert_eq!(
        SideEffectPolicy::from_str(" keep "),
        Ok(SideEffectPolicy::KeepAsStatement)
    );
    assert_eq!(
        SideEffectPolicy::from_str("false"),
        Ok(SideEffectPolicy::Drop)
    );
    assert_eq!(
        SideEffectPolicy::from_str("drop"),
        Ok(SideEffectPolicy::Drop)
    );
    assert_eq!(
        SideEffectPolicy::from_str("refuse"),
        Ok(SideEffectPolicy::Refuse)
    );

    for bad in ["yes", "no", "ignore", ""] {
        assert_eq!(
            SideEffectPolicy::from_str(bad),
            Err(Refusal::InvalidOption(
                format!("unknown side-effect policy `{bad}`").into()
            ))
        );
    }
}

#[test]
fn option_specs_and_provider_options_cover_methods_constructors_and_kotlin() {
    let src = "\
import java.io.IOException;
class Calc {
    Calc(int seed) {}
    private void helper() {}
    void pkgMethod(int a, String... rest) throws IOException {}
}
// file: Kt.kt
class Kt {
    fun f(a: Int): Int = a
}";
    let writer = workspace("Calc.java", src);
    let db = writer.test_db().db();
    let java_file = writer.source_file(0);
    let kt_file = writer.source_file(1);

    // Package-private method with varargs and throws.
    let (_, pkg_sym) = find_symbol(&writer, "pkgMethod(int a");
    let specs = option_specs(db, java_file, pkg_sym);
    assert_eq!(specs.len(), 7);
    assert_eq!(specs[0].key, OPT_NAME);
    assert_eq!(specs[0].default, "pkgMethod");
    assert_eq!(specs[1].key, OPT_RETURN_TYPE);
    assert_eq!(specs[1].default, "void");
    assert_eq!(specs[2].key, OPT_ACCESS);
    assert_eq!(specs[2].default, "package");
    assert_eq!(specs[3].key, OPT_PARAMETERS);
    assert_eq!(specs[3].default, "#0 int a, #1 String... rest");
    assert_eq!(specs[4].key, OPT_THROWS);
    assert_eq!(specs[4].default, "IOException");
    assert_eq!(specs[5].key, OPT_KEEP_DELEGATING_OVERLOAD);
    assert_eq!(specs[5].default, "false");
    assert_eq!(specs[6].key, OPT_KEEP_SIDE_EFFECTS);
    assert_eq!(specs[6].default, "true");

    // Provider options map choice kinds for access, delegate, and side effects.
    let pkg_off =
        TextSize::try_from(java_file.content(db).find("pkgMethod(int a").unwrap()).unwrap();
    let offers = ChangeSignature.offer_range(db, java_file, TextRange::empty(pkg_off));
    assert_eq!(offers.len(), 1);
    let opts = ChangeSignature.options(db, java_file, &offers[0].1);
    assert_eq!(opts.len(), 7);
    assert_eq!(opts[0].kind, OptionKind::Text);
    assert_eq!(opts[1].kind, OptionKind::Text);
    assert_eq!(
        opts[2].kind,
        OptionKind::Choice(vec![
            SmolStr::new_static("public"),
            SmolStr::new_static("protected"),
            SmolStr::new_static("package"),
            SmolStr::new_static("private"),
        ])
    );
    assert_eq!(opts[3].kind, OptionKind::Text);
    assert_eq!(opts[4].kind, OptionKind::Text);
    assert_eq!(
        opts[5].kind,
        OptionKind::Choice(vec![
            SmolStr::new_static("false"),
            SmolStr::new_static("true"),
        ])
    );
    assert_eq!(
        opts[6].kind,
        OptionKind::Choice(vec![
            SmolStr::new_static("true"),
            SmolStr::new_static("false"),
            SmolStr::new_static("refuse"),
        ])
    );

    // Constructor omits `name` and `return_type`.
    let (_, ctor_sym) = find_symbol(&writer, "Calc(int seed)");
    let ctor_specs = option_specs(db, java_file, ctor_sym);
    let ctor_keys: Vec<&str> = ctor_specs.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(
        ctor_keys,
        vec![
            OPT_ACCESS,
            OPT_PARAMETERS,
            OPT_THROWS,
            OPT_KEEP_DELEGATING_OVERLOAD,
            OPT_KEEP_SIDE_EFFECTS,
        ]
    );
    assert_eq!(ctor_specs[0].default, "package");
    assert_eq!(ctor_specs[1].default, "#0 int seed");

    // Private method defaults access to "private".
    let (_, priv_sym) = find_symbol(&writer, "helper()");
    let priv_specs = option_specs(db, java_file, priv_sym);
    assert_eq!(priv_specs[2].default, "private");
    assert_eq!(priv_specs[3].default, "");

    // Kotlin function returns empty option_specs.
    let kt_off = TextSize::try_from(kt_file.content(db).find("f(a: Int)").unwrap()).unwrap();
    let kt_sym = symbol_at(db, kt_file, kt_off).unwrap();
    assert!(option_specs(db, kt_file, kt_sym).is_empty());

    // Non-ChangeSignature CodeActionData returns empty options.
    let other_data = CodeActionData::AddImport {
        fqn: SmolStr::new_static("java.io.IOException"),
    };
    assert!(
        ChangeSignature
            .options(db, java_file, &other_data)
            .is_empty()
    );
}

#[test]
fn from_answers_parses_all_parameter_entry_forms_and_round_trips_to_answers() {
    let current = sample_method_sig();
    let parsed = ChangeSignatureOptions::from_answers(
        &current,
        &answers_map(&[
            (OPT_NAME, "run"),
            (OPT_RETURN_TYPE, "long"),
            (OPT_ACCESS, "public"),
            (
                OPT_PARAMETERS,
                "#0 :count, +boolean flag = true, String... rest = , #1 Object[] items",
            ),
            (OPT_THROWS, "IOException, SQLException"),
            (OPT_KEEP_DELEGATING_OVERLOAD, "true"),
            (OPT_KEEP_SIDE_EFFECTS, "refuse"),
        ]),
    )
    .unwrap();

    assert_eq!(parsed.name.as_deref(), Some("run"));
    assert_eq!(parsed.return_type.as_deref(), Some("long"));
    assert_eq!(parsed.access, Some(AccessModifier::Public));
    assert_eq!(
        parsed.throws,
        Some(vec!["IOException".into(), "SQLException".into()])
    );
    assert!(parsed.keep_delegating_overload);
    assert_eq!(parsed.side_effect_policy, SideEffectPolicy::Refuse);
    assert_eq!(
        parsed.parameters,
        Some(vec![
            ParameterChange::Existing {
                old_index: 0,
                new_type: None,
                new_name: Some("count".into()),
                is_vararg: None,
            },
            ParameterChange::Added {
                ty: "boolean".into(),
                name: "flag".into(),
                default_value: "true".into(),
                is_vararg: false,
            },
            ParameterChange::Added {
                ty: "String".into(),
                name: "rest".into(),
                default_value: "".into(),
                is_vararg: true,
            },
            ParameterChange::Existing {
                old_index: 1,
                new_type: Some("Object[]".into()),
                new_name: Some("items".into()),
                is_vararg: Some(false),
            },
        ])
    );

    // Round-trip through `to_answers` -> `from_answers`.
    let encoded = parsed.to_answers(&current);
    let round_tripped = ChangeSignatureOptions::from_answers(&current, &encoded).unwrap();
    assert_eq!(round_tripped, parsed);
}

#[test]
fn from_answers_supports_type_only_indexed_param_and_natural_param_matching() {
    let current = sample_method_sig();

    // `#0 long` is a type-only replacement keeping parameter name `a`.
    let type_only = ChangeSignatureOptions::from_answers(
        &current,
        &answers_map(&[(OPT_PARAMETERS, "#0 long")]),
    )
    .unwrap();
    assert_eq!(
        type_only.parameters,
        Some(vec![ParameterChange::Existing {
            old_index: 0,
            new_type: Some("long".into()),
            new_name: None,
            is_vararg: None,
        }])
    );

    // Natural `<type> <name>` matches unclaimed existing parameters by name.
    let natural = ChangeSignatureOptions::from_answers(
        &current,
        &answers_map(&[(OPT_PARAMETERS, "long a, String[] tags")]),
    )
    .unwrap();
    assert_eq!(
        natural.parameters,
        Some(vec![
            ParameterChange::Existing {
                old_index: 0,
                new_type: Some("long".into()),
                new_name: None,
                is_vararg: None,
            },
            ParameterChange::Existing {
                old_index: 1,
                new_type: Some("String[]".into()),
                new_name: None,
                is_vararg: Some(false),
            },
        ])
    );

    // Empty parameters string yields `Some(vec![])`, empty throws yields `Some(vec![])`.
    let cleared = ChangeSignatureOptions::from_answers(
        &current,
        &answers_map(&[(OPT_PARAMETERS, "   "), (OPT_THROWS, "   ")]),
    )
    .unwrap();
    assert_eq!(cleared.parameters, Some(Vec::new()));
    assert_eq!(cleared.throws, Some(Vec::new()));

    // Unchanged name/return/access produce `None` in options.
    let unchanged = ChangeSignatureOptions::from_answers(
        &current,
        &answers_map(&[
            (OPT_NAME, "compute"),
            (OPT_RETURN_TYPE, "int"),
            (OPT_ACCESS, "protected"),
        ]),
    )
    .unwrap();
    assert_eq!(unchanged.name, None);
    assert_eq!(unchanged.return_type, None);
    assert_eq!(unchanged.access, None);
}

#[test]
fn from_answers_parses_commas_quotes_brackets_and_comparisons_in_defaults() {
    let current = sample_ctor_sig();
    let parsed = ChangeSignatureOptions::from_answers(
        &current,
        &answers_map(&[(
            OPT_PARAMETERS,
            concat!(
                "#0, ",
                "String s = \"a, b = c\", ",
                "String esc = \"a\\\", b\", ",
                "char ch = ',', ",
                "boolean eq = 1 == 2, ",
                "boolean ne = 1 != 2, ",
                "boolean le = 1 <= 2, ",
                "boolean ge = 1 >= 2, ",
                "boolean lt = 1 < 2, ",
                "int shl = 1 << 2, ",
                "int shr = 8 >> 1, ",
                "java.util.Map<String, Integer> map = new java.util.HashMap<String, Integer>(), ",
                "int[] arr = new int[]{1, 2}, ",
                "int call = Math.max(1, 2)"
            ),
        )]),
    )
    .unwrap();
    let params = parsed.parameters.unwrap();
    assert_eq!(params.len(), 14);
    assert_eq!(
        params[8],
        ParameterChange::Added {
            ty: "boolean".into(),
            name: "lt".into(),
            default_value: "1 < 2".into(),
            is_vararg: false,
        }
    );
    assert_eq!(
        params[9],
        ParameterChange::Added {
            ty: "int".into(),
            name: "shl".into(),
            default_value: "1 << 2".into(),
            is_vararg: false,
        }
    );
    assert_eq!(
        params[10],
        ParameterChange::Added {
            ty: "int".into(),
            name: "shr".into(),
            default_value: "8 >> 1".into(),
            is_vararg: false,
        }
    );
    assert_eq!(
        params[11],
        ParameterChange::Added {
            ty: "java.util.Map<String, Integer>".into(),
            name: "map".into(),
            default_value: "new java.util.HashMap<String, Integer>()".into(),
            is_vararg: false,
        }
    );
    assert_eq!(
        params[1],
        ParameterChange::Added {
            ty: "String".into(),
            name: "s".into(),
            default_value: "\"a, b = c\"".into(),
            is_vararg: false,
        }
    );
    assert_eq!(
        params[2],
        ParameterChange::Added {
            ty: "String".into(),
            name: "esc".into(),
            default_value: "\"a\\\", b\"".into(),
            is_vararg: false,
        }
    );
    assert_eq!(
        params[3],
        ParameterChange::Added {
            ty: "char".into(),
            name: "ch".into(),
            default_value: "','".into(),
            is_vararg: false,
        }
    );
    assert_eq!(
        params[4],
        ParameterChange::Added {
            ty: "boolean".into(),
            name: "eq".into(),
            default_value: "1 == 2".into(),
            is_vararg: false,
        }
    );
    assert_eq!(
        params[12],
        ParameterChange::Added {
            ty: "int[]".into(),
            name: "arr".into(),
            default_value: "new int[]{1, 2}".into(),
            is_vararg: false,
        }
    );
    assert_eq!(
        params[13],
        ParameterChange::Added {
            ty: "int".into(),
            name: "call".into(),
            default_value: "Math.max(1, 2)".into(),
            is_vararg: false,
        }
    );
}

#[test]
fn from_answers_refuses_all_malformed_option_values() {
    let method = sample_method_sig();
    let ctor = sample_ctor_sig();

    // Method malformed answers.
    let method_cases = [
        (OPT_NAME, "", "method name must not be empty"),
        (OPT_RETURN_TYPE, "   ", "return type must not be empty"),
        (OPT_ACCESS, "internal", "unknown access modifier"),
        (
            OPT_KEEP_DELEGATING_OVERLOAD,
            "yes",
            "expects `true` or `false`",
        ),
        (OPT_KEEP_SIDE_EFFECTS, "maybe", "unknown side-effect policy"),
        ("bogus_key", "1", "unknown option `bogus_key`"),
        (OPT_THROWS, "IOException, ", "empty type in throws clause"),
        (OPT_THROWS, ", IOException", "empty type in throws clause"),
        (OPT_PARAMETERS, "#0, ", "empty entry in parameter list"),
        (OPT_PARAMETERS, "#", "expected 0-based parameter index"),
        (OPT_PARAMETERS, "#abc", "expected 0-based parameter index"),
        (OPT_PARAMETERS, "#9", "parameter index #9 out of range"),
        (OPT_PARAMETERS, "#0, #0", "duplicate parameter index #0"),
        (OPT_PARAMETERS, "#0 :", "expected parameter name after `:`"),
        (OPT_PARAMETERS, "int x =", "requires a default argument"),
        (OPT_PARAMETERS, "int unknown", "requires a default argument"),
        (OPT_PARAMETERS, "... x = 0", "missing type before `...`"),
        (OPT_PARAMETERS, "singleToken", "expected `<type> <name>`"),
    ];
    for (key, value, expected_msg) in method_cases {
        let err = ChangeSignatureOptions::from_answers(&method, &answers_map(&[(key, value)]))
            .unwrap_err();
        assert!(
            matches!(err, Refusal::InvalidOption(_)) && err.to_string().contains(expected_msg),
            "key={key} value={value}: expected `{expected_msg}`, got {err}"
        );
    }

    // Constructor-specific rules: cannot rename, cannot set non-empty return type,
    // but empty return_type and same name are accepted.
    assert!(
        ChangeSignatureOptions::from_answers(&ctor, &answers_map(&[(OPT_NAME, "Other")]))
            .unwrap_err()
            .to_string()
            .contains("cannot rename a constructor")
    );
    assert!(
        ChangeSignatureOptions::from_answers(&ctor, &answers_map(&[(OPT_RETURN_TYPE, "void")]))
            .unwrap_err()
            .to_string()
            .contains("constructor has no return type")
    );
    let ok_ctor = ChangeSignatureOptions::from_answers(
        &ctor,
        &answers_map(&[(OPT_NAME, "Box"), (OPT_RETURN_TYPE, "")]),
    )
    .unwrap();
    assert_eq!(ok_ctor.name, None);
    assert_eq!(ok_ctor.return_type, None);
}

#[test]
fn to_answers_encodes_drop_policy_and_existing_param_shorthands() {
    let current = sample_method_sig();
    let opts = ChangeSignatureOptions {
        parameters: Some(vec![
            ParameterChange::Existing {
                old_index: 0,
                new_type: None,
                new_name: None,
                is_vararg: None,
            },
            ParameterChange::Existing {
                old_index: 1,
                new_type: None,
                new_name: Some("labels".into()),
                is_vararg: None,
            },
        ]),
        side_effect_policy: SideEffectPolicy::Drop,
        ..Default::default()
    };
    let encoded = opts.to_answers(&current);
    assert_eq!(
        encoded.get(OPT_PARAMETERS).map(SmolStr::as_str),
        Some("#0, #1 :labels")
    );
    assert_eq!(
        encoded.get(OPT_KEEP_SIDE_EFFECTS).map(SmolStr::as_str),
        Some("drop")
    );
    assert!(!encoded.contains_key(OPT_KEEP_DELEGATING_OVERLOAD));
}

#[test]
fn keep_delegating_overload_toggle_generates_overload_and_leaves_callers_alone() {
    let src = "\
class Calc {
    int add(int a) { return a; }
    int use() { return add(5); }
}";
    assert_changes(
        "Calc.java",
        src,
        "add(int a)",
        &[
            (OPT_PARAMETERS, "#0, int b = 10"),
            (OPT_KEEP_DELEGATING_OVERLOAD, "true"),
        ],
        &[
            "int add(int a) { return add(a, 10); }",
            "int add(int a, int b) { return a; }",
            "return add(5);",
        ],
    );

    assert_changes(
        "Calc.java",
        src,
        "add(int a)",
        &[
            (OPT_PARAMETERS, "#0, int b = 10"),
            (OPT_KEEP_DELEGATING_OVERLOAD, "false"),
        ],
        &["int add(int a, int b) { return a; }", "return add(5, 10);"],
    );
}

#[test]
fn side_effect_policy_options_keep_drop_or_refuse_removed_argument() {
    let src = "\
class Calc {
    int side() { return 1; }
    void take(int unused) {}
    void use() {
        take(side());
    }
}";
    assert_changes(
        "Calc.java",
        src,
        "take(int unused)",
        &[(OPT_PARAMETERS, ""), (OPT_KEEP_SIDE_EFFECTS, "keep")],
        &["void take() {}", "side();", "take();"],
    );
    assert_changes(
        "Calc.java",
        src,
        "take(int unused)",
        &[(OPT_PARAMETERS, ""), (OPT_KEEP_SIDE_EFFECTS, "drop")],
        &["void take() {}", "take();"],
    );
    assert_refuses(
        "Calc.java",
        src,
        "take(int unused)",
        &[(OPT_PARAMETERS, ""), (OPT_KEEP_SIDE_EFFECTS, "refuse")],
        "evaluated in another order",
    );
}

#[test]
fn visibility_option_changes_java_access_and_widens_kotlin_overrider() {
    let src = "\
public class Base {
    protected void run() {}
}
// file: Sub.kt
class Sub : Base() {
    protected override fun run() {}
}";
    assert_changes(
        "Base.java",
        src,
        "run()",
        &[(OPT_ACCESS, "public")],
        &["public void run() {}", "public override fun run() {}"],
    );
}

#[test]
fn duplicate_cli_option_key_in_compute_with_options_returns_invalid_option() {
    let src = "class Box { void f(int a) {} }";
    let writer = workspace("Box.java", src);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let off = TextSize::try_from(file.content(db).find("f(int a)").unwrap()).unwrap();
    let offers = ChangeSignature.offer_range(db, file, TextRange::empty(off));
    let data = &offers[0].1;

    let err = ChangeSignature
        .compute_with_options(
            &[],
            db,
            file,
            data,
            &FormatOptions::default(),
            &[
                (OPT_NAME.to_owned(), "g".to_owned()),
                (OPT_NAME.to_owned(), "h".to_owned()),
            ],
        )
        .unwrap()
        .unwrap_err();
    assert!(
        matches!(err, TransactionError::InvalidOption { ref key, ref reason }
            if key == OPT_NAME && reason.contains("duplicate option")),
        "unexpected error: {err:?}"
    );

    // Non-duplicate CLI option merges cleanly via compute_refactoring_with_options.
    let tx = compute_action_with_options(db, file, data, &[(OPT_NAME.to_owned(), "g".to_owned())])
        .unwrap();
    let edited = apply(file.content(db), &tx.file_edits[0].edits);
    assert!(edited.contains("void g(int a) {}"), "{edited}");

    // Echoing all defaults back returns NoChange.
    let no_op = apply_answers(
        "Box.java",
        src,
        "f(int a)",
        &[
            (OPT_NAME, "f"),
            (OPT_RETURN_TYPE, "void"),
            (OPT_ACCESS, "package"),
        ],
    );
    assert_eq!(no_op, Err(TransactionError::Refused(Refusal::NoChange)));
}
