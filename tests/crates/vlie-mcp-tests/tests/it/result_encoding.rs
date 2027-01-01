// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use vlie_mcp::{EvalItem, EvalOutcome, bound_evaluation};
use vlie_mcp::result::{
    bounded_content, bounded_response, reset_result_counters, result_counters, text_block,
    text_block_size,
};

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
fn result_size_preflight_does_not_build_text_blocks() {
    let text: String = (0..=31).map(|code| char::from_u32(code).unwrap()).collect();
    let text = format!("{text}\\\"é😀").repeat(128);
    let mut outcome =
        EvalOutcome::success(vec![EvalItem::Result(text.clone())]).with_text_sources(text.clone());
    reset_result_counters();
    let answer = bounded_content(&mut outcome, 64 * 1024, true);
    assert_eq!(answer["isError"], false);
    assert_eq!(answer["content"][0]["text"], text);
    assert_eq!(answer["content"][1]["text"], text);
    assert_eq!(result_counters().text_blocks, 2);
    let text_size = text_block_size(&text);
    assert_eq!(text_size, text_block(text).to_string().len());
    assert_eq!(
        text_block_size(""),
        text_block(String::new()).to_string().len()
    );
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
fn minimum_transaction_estimate_does_not_copy_diagnostic_payloads() {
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
    reset_result_counters();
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
    let bytes = result_counters().minimum_copy_bytes;
    assert!((1..=512).contains(&bytes), "{bytes} bytes");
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
fn trimming_diagnostics_does_not_reserialize_the_remaining_evaluation() {
    let diagnostics: Vec<_> = (0..256)
        .map(|id| json!({"id":id,"message":"😀\nerror"}))
        .collect();
    let evaluation = json!({
        "ok":false,"result":null,"truncated":false,
        "stats":{"diff_bytes":0},
        "tx":{"status":"rolled_back","files_changed":1,"diff":"", "diagnostics_delta":{"fixed":2,"introduced":diagnostics}}
    });
    reset_result_counters();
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
    let checks = result_counters().evaluation_size_checks;
    assert!(checks <= 8, "{checks} entire evaluation encodings");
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
