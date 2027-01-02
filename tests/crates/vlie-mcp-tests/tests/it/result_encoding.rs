// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use proptest::prelude::*;
use serde_json::{Value, json};
use vlie_mcp::result::{bounded_content, bounded_response};
use vlie_mcp::{EvalItem, EvalOutcome, bound_evaluation};

#[test]
fn modern_structured_text_copy_fits_without_displacing_result_or_provenance() {
    let records = "{\"file\":\"Clean.java\",\"text_source\":\"overlay\"}\n";
    let outcome = EvalOutcome::success(vec![
        EvalItem::Result("42\n".into()),
        EvalItem::Diagnostic {
            object: json!({"file":"A.java","message":"escaped \" 😀\n"}),
            text: "A.java: diagnostic".into(),
        },
    ])
    .with_text_sources(records.into());
    let answer = bounded_response(outcome.clone(), 4096, true, "test");
    let blocks = answer["content"].as_array().unwrap();
    assert_eq!(blocks[0]["text"], "42\n");
    assert_eq!(blocks[1]["text"], "A.java: diagnostic");
    assert_eq!(blocks.last().unwrap()["text"], records);
    assert_eq!(blocks.len(), 4, "{answer}");
    let duplicate: Value = serde_json::from_str(blocks[2]["text"].as_str().unwrap()).unwrap();
    assert_eq!(duplicate, answer["structuredContent"]);
    let exact = answer.to_string().len();
    let at_bound = bounded_response(outcome.clone(), exact, true, "test");
    assert_eq!(at_bound, answer);
    let below = bounded_response(outcome.clone(), exact - 1, true, "test");
    assert!(below.to_string().len() < exact, "{below}");
    assert_eq!(below["structuredContent"], answer["structuredContent"]);
    assert_eq!(below["content"], json!([blocks[0], blocks[1], blocks[3]]));
    assert_eq!(below["isError"], false);
    let legacy = bounded_response(outcome, 4096, false, "test");
    assert_eq!(legacy["content"], below["content"]);
}

#[test]
fn escaped_result_and_provenance_fit_the_exact_bound() {
    let text: String = (0..=31).map(|code| char::from_u32(code).unwrap()).collect();
    let text = format!("{text}\\\"é😀").repeat(128);
    let mut outcome =
        EvalOutcome::success(vec![EvalItem::Result(text.clone())]).with_text_sources(text.clone());
    let answer = bounded_content(&mut outcome, 64 * 1024, true);
    assert_eq!(answer["isError"], false);
    assert_eq!(answer["content"][0]["text"], text);
    assert_eq!(answer["content"][1]["text"], text);
    assert_eq!(answer["content"].as_array().unwrap().len(), 2);
    let exact = answer.to_string().len();
    assert_eq!(bounded_content(&mut outcome, exact, true), answer);
    let below = bounded_content(&mut outcome, exact - 1, true);
    assert_eq!(below["isError"], true);
    assert_eq!(
        below["content"].as_array().unwrap().last().unwrap()["text"],
        text
    );
    assert!(below.to_string().len() < exact);

    let mut empty = EvalOutcome::success(vec![
        EvalItem::Text("x".repeat(300)),
        EvalItem::Text(String::new()),
    ]);
    let answer = bounded_content(&mut empty, 4096, true);
    assert_eq!(answer["content"][1], json!({"type":"text","text":""}));
    let exact = answer.to_string().len();
    assert_eq!(bounded_content(&mut empty, exact, true), answer);
    let below = bounded_content(&mut empty, exact - 1, true);
    assert_eq!(below["truncated"], true);
    assert!(below.to_string().len() < exact);
}

#[test]
fn diagnostic_summary_cannot_cut_a_script_value() {
    let value = json!("x".repeat(120)).to_string();
    let mut outcome = EvalOutcome::success(vec![
        EvalItem::Result(value),
        EvalItem::Diagnostic {
            object: json!({"file":"A.java","message":"x".repeat(256)}),
            text: "large diagnostic".into(),
        },
    ]);
    let answer = bounded_content(&mut outcome, 256, true);
    assert!(answer.to_string().len() <= 256, "{answer}");
    assert_eq!(answer["isError"], true, "{answer}");
    assert!(
        answer["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("max_output_bytes"),
        "{answer}"
    );
}

#[test]
fn oversized_script_value_keeps_fitting_provenance() {
    let records = "{\"file\":\"A.java\",\"text_source\":\"overlay\"}\n";
    let mut outcome =
        EvalOutcome::success(vec![EvalItem::Result(json!("x".repeat(1000)).to_string())])
            .with_text_sources(records.into());
    let answer = bounded_content(&mut outcome, 512, true);
    assert!(answer.to_string().len() <= 512, "{answer}");
    assert_eq!(answer["isError"], true, "{answer}");
    assert_eq!(
        answer["content"].as_array().unwrap().last().unwrap()["text"],
        records,
        "{answer}"
    );
}

#[test]
fn transaction_rebudgeting_cannot_report_success_without_required_provenance() {
    let records = format!(
        "{}\n",
        json!({"file":"x".repeat(280),"text_source":"overlay"})
    );
    let evaluation = json!({
        "ok": true,
        "result": 1,
        "tx": {"status":"read_only","files_changed":0,"diff":""},
        "truncated": false,
        "stats": {"diff_bytes":0}
    });
    let answer = bounded_content(
        &mut EvalOutcome::success(vec![EvalItem::Result("1\n".into())])
            .with_text_sources(records)
            .with_evaluation(evaluation),
        512,
        true,
    );
    assert_eq!(answer["isError"], true, "{answer}");
    assert_eq!(answer["structuredContent"]["ok"], false, "{answer}");
    assert!(answer.to_string().len() <= 512, "{answer}");
}

#[test]
fn provenance_only_result_does_not_reserve_an_unneeded_summary() {
    let records = format!(
        "{}\n",
        json!({"file": "x".repeat(80), "text_source":"overlay"})
    );
    let answer = bounded_content(
        &mut EvalOutcome::success(vec![]).with_text_sources(records.clone()),
        256,
        true,
    );
    assert!(answer.to_string().len() <= 256, "{answer}");
    assert_eq!(answer["isError"], false, "{answer}");
    assert_eq!(answer["content"][0]["text"], records, "{answer}");
}

#[test]
fn small_transaction_value_survives_trimming_a_large_diagnostic_delta() {
    let evaluation = json!({
        "ok": false,
        "result": 42,
        "tx": {
            "status": "rolled_back",
            "files_changed": 1,
            "diff": "",
            "diagnostics_delta": {
                "fixed": 2,
                "introduced": vec![json!({"message":"x".repeat(1024)}); 10]
            },
            "error": "validation rejected the edit"
        },
        "truncated": false,
        "stats": {"diff_bytes": 1000}
    });
    let answer = bound_evaluation(evaluation, 512);
    assert_eq!(answer["result"], 42, "{answer}");
    assert_eq!(answer["tx"]["diagnostics_delta"]["fixed"], 2, "{answer}");
    assert_eq!(answer["truncated"], true, "{answer}");
    assert!(answer.to_string().len() <= 512, "{answer}");
}

#[test]
fn cli_evaluation_metadata_fits_the_minimum_bound() {
    let evaluation = json!({
        "ok": false,
        "result": "x".repeat(4096),
        "tx": {
            "status": "restore_incomplete",
            "files_changed": u64::MAX,
            "diff": "",
            "diagnostics_delta": {"fixed": u64::MAX, "introduced": []},
            "error": "failed to restore"
        },
        "truncated": false,
        "stats": {"diff_bytes": u64::MAX}
    });
    let answer = bound_evaluation(evaluation, 255);
    assert_eq!(answer["tx"]["status"], "restore_incomplete", "{answer}");
    assert_eq!(answer["tx"]["files_changed"], u64::MAX, "{answer}");
    assert_eq!(answer["stats"]["diff_bytes"], u64::MAX, "{answer}");
    assert_eq!(
        answer["tx"]["diagnostics_delta"]["fixed"],
        u64::MAX,
        "{answer}"
    );
    assert!(answer.to_string().len() <= 255, "{answer}");
}

#[test]
fn large_diagnostic_payloads_leave_mandatory_transaction_metadata() {
    let evaluation = json!({
        "ok": false,
        "result": null,
        "tx": {
            "status": "rolled_back",
            "files_changed": 1,
            "diff": "",
            "diagnostics_delta": {
                "fixed": 2,
                "introduced": vec![json!({"message":"x".repeat(1024)}); 64]
            },
            "error": "validation rejected the edit"
        },
        "truncated": false,
        "stats": {"diff_bytes": 1000}
    });
    let answer = bounded_content(
        &mut EvalOutcome::success(vec![EvalItem::Result("null\n".into())])
            .with_evaluation(evaluation),
        512,
        true,
    );
    assert_eq!(answer["structuredContent"]["tx"]["status"], "rolled_back");
    assert_eq!(
        answer["structuredContent"]["tx"]["diagnostics_delta"]["fixed"],
        2
    );
    assert!(answer.to_string().len() <= 512, "{answer}");
    assert_eq!(answer["structuredContent"]["tx"]["files_changed"], 1);
    assert_eq!(answer["structuredContent"]["stats"]["diff_bytes"], 1000);
    assert!(
        answer["structuredContent"]["tx"]["diagnostics_delta"]["introduced"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(answer["structuredContent"]["truncated"], true);
}

#[test]
fn malformed_evaluation_metadata_is_a_tool_error() {
    for evaluation in [json!([]), json!({"ok":true,"tx":[],"stats":{}})] {
        let answer = bounded_content(
            &mut EvalOutcome::success(vec![]).with_evaluation(evaluation.clone()),
            256,
            true,
        );
        assert_eq!(answer["isError"], true, "{answer}");
        assert!(answer.to_string().len() <= 256, "{answer}");
        let direct = bound_evaluation(evaluation, 255);
        assert_eq!(direct["ok"], false, "{direct}");
        assert!(direct.to_string().len() <= 255, "{direct}");
    }
}

#[test]
fn transaction_result_keeps_status_under_the_byte_limit() {
    let diff = "-old\n+élan\n".repeat(1000);
    let evaluation = json!({"ok":true,"result":42,"tx":{"status":"dry_run","files_changed":2,"diff":diff},"truncated":false,"stats":{"diff_bytes":diff.len()}});
    let full = bounded_content(
        &mut EvalOutcome::success(vec![EvalItem::Result("42\n".into())])
            .with_evaluation(evaluation.clone()),
        64 * 1024,
        true,
    );
    assert_eq!(full["structuredContent"]["tx"]["diff"], diff);
    assert_eq!(full["structuredContent"]["truncated"], false);
    let text_report: Value =
        serde_json::from_str(full["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(text_report["tx"], full["structuredContent"]["tx"]);
    assert_eq!(text_report["result"], full["structuredContent"]["result"]);
    for limit in [256, 400, 512] {
        let mut outcome = EvalOutcome::success(vec![EvalItem::Result("42\n".into())])
            .with_evaluation(evaluation.clone());
        let bounded = bounded_content(&mut outcome, limit, true);
        let result = &bounded["structuredContent"];
        assert_eq!(result["tx"]["status"], "dry_run");
        assert_eq!(result["tx"]["files_changed"], 2);
        assert_eq!(result["stats"]["diff_bytes"], diff.len());
        assert_eq!(result["truncated"], true);
        assert!(diff.starts_with(result["tx"]["diff"].as_str().unwrap()));
        assert!(bounded.to_string().len() <= limit, "{bounded}");
    }
}

#[test]
fn transaction_result_reports_an_oversized_value_as_an_error() {
    let value = json!("x".repeat(1000));
    let evaluation = json!({"ok":true,"result":value,"tx":{"status":"read_only","files_changed":0,"diff":""},"truncated":false,"stats":{"diff_bytes":0}});
    for limit in [256, 400, 512] {
        let mut outcome = EvalOutcome::success(vec![EvalItem::Result(format!("{value}\n"))])
            .with_evaluation(evaluation.clone());
        let answer = bounded_content(&mut outcome, limit, true);
        let result = &answer["structuredContent"];
        assert_eq!(answer["isError"], true, "{answer}");
        assert_eq!(result["ok"], false, "{answer}");
        assert!(result["result"].is_null());
        assert_eq!(result["tx"]["status"], "read_only");
        assert_eq!(result["stats"]["result_bytes"], 1002);
        assert_eq!(result["truncated"], true);
        assert!(answer.to_string().len() <= limit, "{answer}");
    }
}

#[test]
fn transaction_metadata_fits_the_minimum_tool_output_bound() {
    let evaluation = json!({
        "ok": false,
        "result": "x".repeat(4096),
        "tx": {
            "status": "rolled_back",
            "files_changed": 12,
            "diff": "",
            "diagnostics_delta": {"fixed": 2, "introduced": [{"message": "new error"}]},
            "error": "transaction introduces an error"
        },
        "truncated": false,
        "stats": {"diff_bytes": 1000}
    });
    for modern in [false, true] {
        for limit in [256, 257, 288, 512] {
            let answer = bounded_content(
                &mut EvalOutcome::success(vec![EvalItem::Result(format!(
                    "{}\n",
                    evaluation["result"]
                ))])
                .with_evaluation(evaluation.clone()),
                limit,
                modern,
            );
            let result = &answer["structuredContent"];
            assert_eq!(answer["isError"], true, "{answer}");
            assert_eq!(result["tx"]["status"], "rolled_back", "{answer}");
            assert_eq!(result["tx"]["files_changed"], 12, "{answer}");
            assert_eq!(result["tx"]["diagnostics_delta"]["fixed"], 2, "{answer}");
            assert_eq!(result["stats"]["diff_bytes"], 1000, "{answer}");
            assert_eq!(result["truncated"], true, "{answer}");
            assert!(answer.to_string().len() <= limit, "{answer}");
        }
    }
}

#[test]
fn oversized_transaction_metadata_preserves_the_write_outcome() {
    let evaluation = json!({
        "ok": false,
        "result": null,
        "tx": {
            "status": "restore_incomplete",
            "files_changed": u64::MAX,
            "diff": "",
            "diagnostics_delta": {"fixed": u64::MAX, "introduced": []},
            "error": "failed to restore"
        },
        "truncated": false,
        "stats": {"diff_bytes": u64::MAX}
    });
    let answer = bounded_content(
        &mut EvalOutcome::success(vec![]).with_evaluation(evaluation),
        256,
        true,
    );
    let report = &answer["structuredContent"];
    assert_eq!(answer["isError"], true, "{answer}");
    assert_eq!(report["truncated"], true, "{answer}");
    assert_eq!(report["ok"], false, "{answer}");
    assert!(answer["content"].is_array(), "{answer}");
    assert_eq!(report["tx"]["status"], "restore_incomplete", "{answer}");
    assert_eq!(report["tx"]["files_changed"], u64::MAX, "{answer}");
    assert_eq!(report["stats"]["diff_bytes"], u64::MAX, "{answer}");
    assert_eq!(report["tx"]["error"], "max_output_bytes", "{answer}");
    assert!(answer.to_string().len() <= 256, "{answer}");
}

#[test]
fn transaction_result_bounds_introduced_diagnostics_delta_under_limit() {
    let introduced: Vec<Value> = (0..20)
        .map(|i| {
            json!({
                "file": format!("src/p/File{i}.java"),
                "range": {"start": {"line": i, "character": 0}, "end": {"line": i, "character": 5}},
                "severity": "error",
                "code": "J08001",
                "message": "incompatible types: String cannot be converted to int",
                "tags": [],
                "relatedInformation": [],
                "rule": null,
                "codeActions": []
            })
        })
        .collect();
    let evaluation = json!({
        "ok": false,
        "result": null,
        "tx": {
            "status": "rolled_back",
            "files_changed": 1,
            "diff": "",
            "diagnostics_delta": {"fixed": 1, "introduced": introduced},
            "error": "transaction introduces 20 error-level diagnostics"
        },
        "truncated": false,
        "stats": {"diff_bytes": 0}
    });
    let limit = 512;
    let mut outcome =
        EvalOutcome::success(vec![EvalItem::Result("null\n".into())]).with_evaluation(evaluation);
    let bounded = bounded_content(&mut outcome, limit, true);
    let result = &bounded["structuredContent"];
    assert_eq!(bounded["isError"], true, "{bounded}");
    assert_eq!(result["tx"]["status"], "rolled_back", "{bounded}");
    assert_eq!(result["tx"]["diagnostics_delta"]["fixed"], 1, "{bounded}");
    assert_eq!(result["truncated"], true, "{bounded}");
    assert!(
        result["tx"]["diagnostics_delta"]["introduced"]
            .as_array()
            .unwrap()
            .len()
            < 20
    );
    assert!(bounded.to_string().len() <= limit, "{bounded}");
}

#[test]
fn trimming_diagnostics_preserves_the_longest_fitting_ordered_prefix() {
    let diagnostics: Vec<_> = (0..256)
        .map(|id| json!({"id":id,"message":"😀\nerror"}))
        .collect();
    let evaluation = json!({
        "ok":false,"result":null,"truncated":false,
        "stats":{"diff_bytes":0},
        "tx":{"status":"rolled_back","files_changed":1,"diff":"", "diagnostics_delta":{"fixed":2,"introduced":diagnostics}}
    });
    let bounded = bound_evaluation(evaluation, 512);
    assert!(bounded.to_string().len() <= 512);
    let retained = bounded["tx"]["diagnostics_delta"]["introduced"]
        .as_array()
        .unwrap();
    assert!(!retained.is_empty());
    assert!(retained.len() < 256);
    for (index, diagnostic) in retained.iter().enumerate() {
        assert_eq!(diagnostic["id"], index);
    }
    let next_id = retained.len();
    let mut too_large = bounded.clone();
    too_large["tx"]["diagnostics_delta"]["introduced"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":next_id,"message":"😀\nerror"}));
    assert!(too_large.to_string().len() > 512);
    assert_eq!(bounded["tx"]["diagnostics_delta"]["fixed"], 2);
    assert_eq!(bounded["truncated"], true);
}

#[test]
fn bound_evaluation_drops_oversized_result_before_trimming_introduced_errors() {
    let introduced = vec![
        json!({
            "file": "src/p/Use.java",
            "range": {"start": {"line": 3, "character": 12}, "end": {"line": 3, "character": 29}},
            "severity": "error",
            "code": "J08001",
            "message": "incompatible types: boolean cannot be converted to int",
            "tags": [],
            "relatedInformation": [],
            "rule": null,
            "codeActions": []
        }),
        json!({
            "file": "src/p/Use.java",
            "range": {"start": {"line": 4, "character": 16}, "end": {"line": 4, "character": 34}},
            "severity": "error",
            "code": "J08001",
            "message": "incompatible types: int cannot be converted to boolean",
            "tags": [],
            "relatedInformation": [],
            "rule": null,
            "codeActions": []
        }),
    ];
    let evaluation = json!({
        "ok": false,
        "result": "x".repeat(5_000),
        "tx": {
            "status": "rolled_back",
            "files_changed": 1,
            "diff": "",
            "diagnostics_delta": {"fixed": 0, "introduced": introduced},
            "error": "transaction introduces 2 error-level diagnostics"
        },
        "truncated": false,
        "stats": {"diff_bytes": 0}
    });
    let bounded = bound_evaluation(evaluation, 4096);
    assert!(bounded.to_string().len() <= 4096, "{bounded}");
    assert_eq!(bounded["truncated"], true, "{bounded}");
    assert!(bounded["result"].is_null(), "{bounded}");
    assert_eq!(bounded["tx"]["status"], "rolled_back", "{bounded}");
    assert_eq!(
        bounded["tx"]["diagnostics_delta"]["introduced"]
            .as_array()
            .unwrap()
            .len(),
        2,
        "{bounded}"
    );
}

proptest! {
    #[test]
    fn escaped_text_encoding_obeys_exact_byte_boundary_for_generated_strings(
        suffix in proptest::collection::vec(
            prop_oneof![
                any::<char>(),
                proptest::sample::select(vec![
                    'a', '\n', '\t', '\r', '\\', '"', '\0', '\u{1f}', 'é', '漢', '😀',
                ]),
            ],
            1..80,
        ),
    ) {
        let content = format!("{}{}", "prefix".repeat(50), suffix.iter().collect::<String>());
        for modern in [false, true] {
            let mut outcome = EvalOutcome::success(vec![EvalItem::Text(content.clone())]);
            let full = bounded_content(&mut outcome.clone(), 8192, modern);
            let exact = full.to_string().len();
            prop_assert_eq!(&full["content"], &json!([{"type":"text","text":content}]));
            prop_assert_eq!(&full["isError"], &json!(false));
            prop_assert_eq!(bounded_content(&mut outcome.clone(), exact, modern), full);
            let below = bounded_content(&mut outcome, exact - 1, modern);
            prop_assert!(below.to_string().len() < exact, "{}", below);
            prop_assert_eq!(&below["truncated"], &json!(true));
            prop_assert_eq!(&below["summary"]["omittedResults"], &json!(1));
            let prefix = below["content"][0]["text"].as_str().unwrap();
            prop_assert!(content.starts_with(prefix));
            prop_assert_ne!(prefix, content.as_str());
            let end = prefix.len() + content[prefix.len()..].chars().next().unwrap().len_utf8();
            let mut next = below;
            next["content"][0]["text"] = json!(&content[..end]);
            prop_assert!(next.to_string().len() >= exact, "{}", next);
        }
    }
}

#[test]
fn evaluation_metadata_cannot_replace_the_diagnostic_objects() {
    let object = json!({"file":"A.java","message":"actual"});
    let evaluation = json!({
        "ok": true, "result": 1,
        "tx": {"status":"read_only","files_changed":0,"diff":""},
        "truncated": false, "stats": {"diff_bytes":0},
        "diagnostics": [{"file":"Other.java","message":"unpaired"}]
    });
    for modern in [false, true] {
        let answer = bounded_response(
            EvalOutcome::success(vec![EvalItem::Diagnostic {
                object: object.clone(),
                text: "A.java: actual".into(),
            }])
            .with_evaluation(evaluation.clone()),
            4096,
            modern,
            "test",
        );
        assert_eq!(answer["structuredContent"]["diagnostics"], json!([object]));
        assert_eq!(answer["content"][0]["text"], "A.java: actual");
    }
}

#[test]
fn evaluation_metadata_rejects_each_malformed_field() {
    let valid = json!({
        "ok": true, "result": 42,
        "tx": {"status":"dry_run","files_changed":0,"diff":"", "diagnostics_delta":{"fixed":0,"introduced":[]},"error":"fixture message"},
        "truncated": false, "stats": {"diff_bytes":0,"result_bytes":2,"max_output_bytes":4096}
    });
    for (field, invalid) in [
        ("/ok", json!(1)),
        ("/tx/status", json!("staged")),
        ("/tx/files_changed", json!(-1)),
        ("/tx/diff", json!({})),
        ("/tx/error", json!(123)),
        ("/tx/error", json!(null)),
        ("/truncated", json!("false")),
        ("/stats/diff_bytes", json!(0.5)),
        ("/stats/result_bytes", json!(null)),
        ("/stats/max_output_bytes", json!(-1)),
        ("/stats/max_output_bytes", json!("4096")),
        ("/stats/max_output_bytes", json!(null)),
        ("/tx/diagnostics_delta/fixed", json!("0")),
        ("/tx/diagnostics_delta/introduced", json!({})),
    ] {
        let mut malformed = valid.clone();
        *malformed.pointer_mut(field).unwrap() = invalid;
        let cli = bound_evaluation(malformed.clone(), 4096);
        assert_eq!(cli["ok"], false, "{field}: {cli}");
        assert_eq!(cli["tx"]["status"], "refused");
        assert_eq!(
            cli["tx"]["error"],
            "invalid evaluation metadata from the host"
        );
        let mcp = bounded_content(
            &mut EvalOutcome::success(vec![]).with_evaluation(malformed),
            4096,
            true,
        );
        assert_eq!(mcp["isError"], true, "{field}: {mcp}");
        assert_eq!(
            mcp["content"][0]["text"],
            "invalid evaluation metadata from the host"
        );
    }
    assert_eq!(bound_evaluation(valid.clone(), 4096), valid);
    let valid = bounded_content(
        &mut EvalOutcome::success(vec![]).with_evaluation(valid),
        4096,
        true,
    );
    assert_eq!(valid["isError"], false);
    assert_eq!(valid["structuredContent"]["result"], 42);
    assert_eq!(valid["structuredContent"]["tx"]["error"], "fixture message");
    assert_eq!(
        valid["structuredContent"]["stats"]["max_output_bytes"],
        4096
    );
}

#[test]
fn provenance_survives_when_no_omission_summary_can_fit() {
    let records = "saved provenance".repeat(16);
    let only = EvalOutcome::success(vec![]).with_text_sources(records.clone());
    for modern in [false, true] {
        let exact = bounded_content(&mut only.clone(), 8192, modern)
            .to_string()
            .len();
        let overflow = EvalOutcome::success(vec![EvalItem::Text("x".repeat(1000))])
            .with_text_sources(records.clone());
        for extra in [0, 20] {
            let limit = exact + extra;
            let answer = bounded_content(&mut overflow.clone(), limit, modern);
            assert!(answer.to_string().len() <= limit, "{answer}");
            assert_eq!(answer["isError"], true, "{answer}");
            assert_eq!(answer["content"], json!([{"type":"text","text":records}]));
            assert!(answer.get("summary").is_none());
            if extra == 0 {
                assert!(answer.get("truncated").is_none());
            } else {
                assert_eq!(answer["truncated"], true);
            }
        }
    }
}

#[test]
fn omission_summary_evicts_the_last_retained_item_when_needed() {
    for modern in [false, true] {
        let first = EvalItem::Text("A".repeat(200));
        let second = EvalItem::Text("B".repeat(50));
        let mut complete = EvalOutcome::success(vec![first.clone(), second.clone()]);
        let exact = bounded_content(&mut complete, 8192, modern)
            .to_string()
            .len();
        let mut overflow =
            EvalOutcome::success(vec![first, second, EvalItem::Text("C".repeat(500))]);
        let answer = bounded_content(&mut overflow, exact + 1, modern);
        assert!(answer.to_string().len() <= exact + 1);
        assert_eq!(answer["content"][0]["text"], "A".repeat(200));
        assert_eq!(answer["summary"]["omittedResults"], 2);
        assert_eq!(answer["summary"]["omittedFiles"], 0);
        assert_eq!(answer["truncated"], true);
        assert_eq!(answer["isError"], false);
    }
}

#[test]
fn cli_compact_metadata_keeps_write_outcome_even_with_host_extensions() {
    for has_delta in [false, true] {
        let mut evaluation = json!({
            "ok": true, "result": 1,
            "tx": {"status":"committed","files_changed":u64::MAX,"diff":""},
            "truncated": false, "stats": {"diff_bytes":u64::MAX,"result_bytes":1},
            "extension": "x".repeat(1000)
        });
        if has_delta {
            evaluation["tx"]["diagnostics_delta"] = json!({"fixed":u64::MAX,"introduced":[]});
        }
        let answer = bound_evaluation(evaluation.clone(), 255);
        assert!(answer.to_string().len() <= 255);
        assert_eq!(answer["ok"], false);
        assert_eq!(answer["truncated"], true);
        assert_eq!(answer["tx"]["status"], "committed");
        assert_eq!(answer["tx"]["files_changed"], u64::MAX);
        assert_eq!(answer["stats"]["diff_bytes"], u64::MAX);
        assert!(answer.get("extension").is_none());
        assert_eq!(answer["tx"].get("diagnostics_delta").is_some(), has_delta);
        if has_delta {
            assert_eq!(answer["tx"]["diagnostics_delta"]["fixed"], u64::MAX);
        }
        let full = bound_evaluation(evaluation.clone(), 8192);
        assert_eq!(full, evaluation);
    }
}

#[test]
fn oversized_cli_result_reports_the_exact_serialized_byte_count() {
    let value = json!("😀\n\"".repeat(100));
    let evaluation = json!({
        "ok": true, "result": value,
        "tx": {"status":"read_only","files_changed":0,"diff":""},
        "truncated": false, "stats": {"diff_bytes":0}
    });
    let answer = bound_evaluation(evaluation.clone(), 512);
    let size = value.to_string().len();
    assert_eq!(answer["ok"], false);
    assert_eq!(answer["result"], Value::Null);
    assert_eq!(answer["truncated"], true);
    assert_eq!(answer["stats"]["result_bytes"], size);
    assert_eq!(answer["stats"]["max_output_bytes"], 512);
    assert_eq!(
        answer["tx"]["error"],
        format!("the result takes {size} bytes, over the 512 byte output bound")
    );
    assert!(answer.to_string().len() <= 512);
    assert_eq!(bound_evaluation(evaluation.clone(), 4096), evaluation);
}

#[test]
fn compact_transaction_error_retains_fitting_provenance() {
    let records = "{\"file\":\"A.java\",\"text_source\":\"overlay\"}\n";
    let evaluation = json!({
        "ok": true, "result": 1,
        "tx": {"status":"committed","files_changed":1,"diff":""},
        "truncated": false, "stats": {"diff_bytes":0},
        "extension": "x".repeat(4096)
    });
    for modern in [false, true] {
        let answer = bounded_content(
            &mut EvalOutcome::success(vec![EvalItem::Result("1\n".into())])
                .with_text_sources(records.into())
                .with_evaluation(evaluation.clone()),
            512,
            modern,
        );
        assert_eq!(answer["isError"], true, "{answer}");
        assert_eq!(answer["structuredContent"]["tx"]["status"], "committed");
        assert_eq!(answer["structuredContent"]["tx"]["files_changed"], 1);
        assert_eq!(answer["content"], json!([{"type":"text","text":records}]));
        assert!(answer.to_string().len() <= 512);
        let too_large = bounded_content(
            &mut EvalOutcome::success(vec![EvalItem::Result("1\n".into())])
                .with_text_sources(records.repeat(100))
                .with_evaluation(evaluation.clone()),
            512,
            modern,
        );
        assert_eq!(too_large["isError"], true);
        assert_eq!(too_large["structuredContent"]["tx"]["status"], "committed");
        assert_eq!(too_large["content"], json!([]));
        assert!(too_large.to_string().len() <= 512);
    }
}
