// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use vlie_lsp_protocol::text_source::TextSource;
use vlie_mcp::EvalItem;
use vlied::mcp::*;

#[test]
fn diagnostic_provenance_looks_up_each_file_once() {
    let _cache = crate::engine_test_cache();
    let sources: Vec<_> = (0..128)
        .map(|index| (format!("File{index:03}.java"), "overlay".to_owned()))
        .collect();
    let mut items: Vec<_> = sources
        .iter()
        .rev()
        .map(|(file, _)| EvalItem::Diagnostic {
            object: json!({"file": file}),
            text: file.clone(),
        })
        .collect();
    items.push(EvalItem::Diagnostic {
        object: json!({"file":"other.java"}),
        text: "other".into(),
    });
    SOURCE_LOOKUPS.with(|count| count.set(0));
    let divergent = vec![
        "File001.java".to_owned(),
        "disk.java".to_owned(),
        "disk.java".to_owned(),
    ];
    let merged = merge_text_sources(&sources, &divergent, TextSource::Overlay);
    assert_eq!(merged.get("File001.java"), Some(&"overlay"));
    assert_eq!(merged.get("disk.java"), Some(&"disk"));
    assert_eq!(merged.len(), sources.len() + 1);
    assert_eq!(
        merge_text_sources(&[], &divergent, TextSource::Overlay).get("disk.java"),
        Some(&"overlay")
    );
    let records = name_text_sources(&mut items, &merged);
    assert_eq!(records.lines().count(), sources.len() + 1);
    let paths: Vec<_> = records
        .lines()
        .map(|line| {
            serde_json::from_str::<serde_json::Value>(line).unwrap()["file"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert!(paths.windows(2).all(|pair| pair[0] < pair[1]));
    SOURCE_LOOKUPS.with(|count| assert_eq!(count.get(), items.len()));
    for item in &items[..sources.len()] {
        let EvalItem::Diagnostic { object, .. } = item else {
            panic!("diagnostic");
        };
        assert_eq!(object["text_source"], "overlay");
    }
    let EvalItem::Diagnostic { object, .. } = items.last().unwrap() else {
        panic!("diagnostic");
    };
    assert!(object.get("text_source").is_none());
}
