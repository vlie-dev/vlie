// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;

use super::*;

#[test]
fn a_fold_passes_on_a_range_starting_on_any_of_its_lines() {
    let folds = [Fold { first: 3, last: 4 }, Fold { first: 9, last: 9 }];
    let answer = json!([{"startLine": 4, "endLine": 7}, {"startLine": 9, "endLine": 12},
        {"startLine": 0, "endLine": 2, "kind": "imports"}]);
    assert_eq!(
        folds_start(&answer, &folds),
        Subset {
            passed: true,
            count: 3
        }
    );
    let late = json!([{"startLine": 5, "endLine": 7}, {"startLine": 9, "endLine": 12}]);
    assert!(!folds_start(&late, &folds).passed);
    assert!(!folds_start(&Value::Null, &folds).passed);
    assert!(folds_start(&Value::Null, &[]).passed);
}

#[test]
fn links_pass_on_the_exact_count_and_every_url() {
    let text = "// see https://a.example/x\n/* and http://b.example/ */\n";
    let urls = vec![
        "https://a.example/x".to_string(),
        "http://b.example/".to_string(),
    ];
    let targets = json!([{"range": lsp_range(0, 7, 0, 26), "target": "https://a.example/x"},
        {"range": lsp_range(1, 7, 1, 24), "target": "http://b.example"}]);
    assert!(links_match(&targets, text, &urls).passed);
    let unresolved =
        json!([{"range": lsp_range(0, 7, 0, 26)}, {"range": lsp_range(1, 7, 1, 24)}]);
    assert!(links_match(&unresolved, text, &urls).passed);
    let extra = json!([{"range": lsp_range(0, 7, 0, 26)}, {"range": lsp_range(1, 7, 1, 24)},
        {"range": lsp_range(0, 0, 0, 2), "target": "https://c.example"}]);
    assert_eq!(
        links_match(&extra, text, &urls),
        Subset {
            passed: false,
            count: 3
        }
    );
    assert!(!links_match(&json!([targets[0]]), text, &urls).passed);
    assert!(links_match(&Value::Null, text, &[]).passed);
}

#[test]
fn a_var_hint_passes_on_its_line_with_the_type_in_its_label() {
    let expected = [VarHint {
        line: 9,
        type_name: "ArrayList".into(),
    }];
    let string =
        json!([{"position": {"line": 9, "character": 18}, "label": ": ArrayList<Shape>"}]);
    let parts = json!([{"position": {"line": 9, "character": 18},
        "label": [{"value": ": "}, {"value": "ArrayList", "location": {}}, {"value": "<Shape>"}]}]);
    assert!(hints_cover(&string, &expected).passed);
    assert!(hints_cover(&parts, &expected).passed);
    let other_line = json!([{"position": {"line": 10, "character": 0}, "label": "ArrayList"}]);
    let parameter = json!([{"position": {"line": 9, "character": 40}, "label": "capacity:"}]);
    assert!(!hints_cover(&other_line, &expected).passed);
    assert!(!hints_cover(&parameter, &expected).passed);
    let list = [VarHint {
        line: 9,
        type_name: "List".into(),
    }];
    assert!(!hints_cover(&string, &list).passed);
    assert_eq!(list_count(&parameter), 1);
    assert_eq!(list_count(&Value::Null), 0);
}

#[test]
fn inline_values_pass_when_every_name_is_covered() {
    let text = "    int count = size;\n    use(count, total);\n";
    let names = vec!["count".to_string(), "total".to_string()];
    let answer = json!([
        {"range": lsp_range(1, 8, 1, 13)},
        {"range": lsp_range(1, 15, 1, 20), "variableName": "total", "caseSensitiveLookup": true},
    ]);
    assert_eq!(
        inline_values_cover(&answer, text, &names),
        Subset {
            passed: true,
            count: 2
        }
    );
    let shown = json!([{"range": lsp_range(1, 0, 1, 22), "text": "count = 3, total = 9"}]);
    assert!(inline_values_cover(&shown, text, &names).passed);
    let partial = json!([{"range": lsp_range(1, 0, 1, 22), "text": "counter = 3, total = 9"}]);
    assert!(!inline_values_cover(&partial, text, &names).passed);
    let expression = json!([{"range": lsp_range(0, 16, 0, 20), "expression": "size"}]);
    assert!(!inline_values_cover(&expression, text, &names).passed);
    assert!(!inline_values_cover(&Value::Null, text, &names).passed);
    assert!(inline_values_cover(&Value::Null, text, &[]).passed);
}

fn at(file: &str, range: Span) -> Location {
    Location {
        file: PathBuf::from(file),
        range,
    }
}

fn lsp_range(l: u32, c: u32, el: u32, ec: u32) -> Value {
    json!({"start": {"line": l, "character": c}, "end": {"line": el, "character": ec}})
}

#[test]
fn a_file_uri_decodes_to_its_path() {
    assert_eq!(
        uri_path("file:///tmp/a%20b/C.java"),
        Some(PathBuf::from("/tmp/a b/C.java"))
    );
    assert_eq!(uri_path("jdt://contents/x"), None);
}

#[test]
fn a_location_matches_on_its_file_and_the_identifier_start() {
    let expected = at("/p/A.java", Span(3, 10, 3, 14));
    let hit = json!({"uri": "file:///p/A.java", "range": lsp_range(3, 4, 5, 1)});
    let point = json!([{"uri": "file:///p/A.java", "range": lsp_range(3, 10, 3, 10)}]);
    let link = json!([{"targetUri": "file:///p/A.java", "targetRange": lsp_range(0, 0, 9, 0),
        "targetSelectionRange": lsp_range(3, 10, 3, 14)}]);
    assert!(location_matches(&hit, &expected));
    assert!(location_matches(&point, &expected));
    assert!(location_matches(&link, &expected));
    let other_file = json!({"uri": "file:///p/B.java", "range": lsp_range(3, 10, 3, 14)});
    let ends_before = json!({"uri": "file:///p/A.java", "range": lsp_range(3, 0, 3, 10)});
    assert!(!location_matches(&other_file, &expected));
    assert!(!location_matches(&ends_before, &expected));
    assert!(!location_matches(&Value::Null, &expected));
    assert!(!location_matches(&json!([]), &expected));
    let point_before = json!({"uri": "file:///p/A.java", "range": lsp_range(0, 0, 0, 0)});
    assert!(!location_matches(&point_before, &expected));
}

#[cfg(unix)]
#[test]
fn a_location_matches_through_a_symbolic_link() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("A.java"), "class A {}").unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(dir.path(), &link).unwrap();
    let expected = Location {
        file: link.join("A.java"),
        range: Span(0, 6, 0, 7),
    };
    let uri = format!("file://{}", dir.path().join("A.java").display());
    let answer = json!({"uri": uri, "range": lsp_range(0, 6, 0, 7)});
    assert!(location_matches(&answer, &expected));
}

#[test]
fn references_pass_as_a_subset_and_record_the_count() {
    let expected = [
        at("/p/A.java", Span(1, 4, 1, 5)),
        at("/p/B.java", Span(7, 2, 7, 3)),
    ];
    let all = json!([
        {"uri": "file:///p/A.java", "range": lsp_range(1, 4, 1, 5)},
        {"uri": "file:///p/B.java", "range": lsp_range(7, 2, 7, 3)},
        {"uri": "file:///p/C.java", "range": lsp_range(0, 0, 0, 1)},
    ]);
    let missing = json!([{"uri": "file:///p/A.java", "range": lsp_range(1, 4, 1, 5)}]);
    assert_eq!(
        locations_contain(&all, &expected),
        Subset {
            passed: true,
            count: 3
        }
    );
    assert_eq!(
        locations_contain(&missing, &expected),
        Subset {
            passed: false,
            count: 1
        }
    );
}

#[test]
fn a_cut_short_list_passes_without_the_label_and_a_complete_one_does_not() {
    let cut = json!({"isIncomplete": true, "items": [{"label": "add"}]});
    let complete = json!({"isIncomplete": false, "items": [{"label": "add"}]});
    let empty = json!({"isIncomplete": true, "items": []});
    assert!(completion_covers(&cut, "isNotNull"));
    assert!(completion_covers(&cut, "add"));
    assert!(!completion_covers(&complete, "isNotNull"));
    assert!(!completion_covers(&empty, "isNotNull"));
    assert!(!completion_covers(&json!([{"label": "add"}]), "isNotNull"));
}

#[test]
fn a_completion_passes_on_the_label_without_its_decoration() {
    let array = json!([{"label": "length() : int"}, {"label": "charAt(int index)"}]);
    let list = json!({"isIncomplete": true, "items": [{"label": "x", "filterText": "length"}]});
    assert!(completion_has(&array, "length"));
    assert!(completion_has(&array, "charAt"));
    assert!(completion_has(&list, "length"));
    assert_eq!(completion_count(&array), 2);
    let keywords = json!([{"label": "if"}, {"label": "lengthy"}]);
    assert!(!completion_has(&keywords, "length"));
    assert!(!completion_has(&json!([]), "length"));
    assert!(!completion_has(
        &json!({"isIncomplete": false, "items": []}),
        "length"
    ));
    assert!(!completion_has(&Value::Null, "length"));
    assert!(completion_has(&json!([{"label": "@param"}]), "param"));
}

#[test]
fn an_empty_answer_passes_only_when_it_holds_nothing() {
    assert!(is_empty(&Value::Null));
    assert!(is_empty(&json!([])));
    assert!(is_empty(&json!({"isIncomplete": false, "items": []})));
    assert!(!is_empty(&json!([{"label": "if"}])));
    assert!(!is_empty(&json!({"items": [{"label": "if"}]})));
    let edit = json!({"changes": {"file:///p/A.java": [{"newText": "x"}]}});
    assert!(!is_empty(&edit));
    assert!(!is_empty(&json!({})));
}

#[test]
fn a_symbol_list_passes_when_it_holds_every_name() {
    let hierarchical = json!([{"name": "App", "kind": 5, "children": [
        {"name": "main(String[])", "kind": 6}, {"name": "count", "kind": 8}]}]);
    let flat = json!([{"name": "App", "kind": 5, "location": {}},
        {"name": "main", "kind": 6, "location": {}}]);
    let names = vec!["App".to_string(), "main".to_string()];
    assert_eq!(
        symbols_contain(&hierarchical, &names),
        Subset {
            passed: true,
            count: 3
        }
    );
    assert!(symbols_contain(&flat, &names).passed);
    let short = json!([{"name": "App", "kind": 5}]);
    assert!(!symbols_contain(&short, &names).passed);
    let supers = json!([{"name": "Shape", "kind": 11}]);
    assert!(supertypes_contain(&supers, &["shapes.Shape".to_string()]).passed);
    assert!(!supertypes_contain(&supers, &["a.Outer$Inner".to_string()]).passed);
}

#[test]
fn a_diagnostic_passes_when_an_error_covers_the_line() {
    let push = json!({"uri": "file:///p/A.java", "diagnostics": [
        {"range": lsp_range(4, 0, 6, 2), "severity": 1, "message": "x"}]});
    let pull = json!({"kind": "full", "items": [
        {"range": lsp_range(5, 3, 5, 9), "severity": 2, "message": "w"}]});
    assert!(error_on_line(&push, 5));
    assert!(!error_on_line(&push, 7));
    assert!(!error_on_line(&pull, 5));
    assert_eq!(error_count(&push), 1);
    assert_eq!(error_count(&pull), 0);
}

#[test]
fn signature_help_passes_on_its_name_and_active_parameter() {
    let help = json!({"signatures": [{"label": "add(E e)"}, {"label": "add(int index, E e)",
        "activeParameter": 1}], "activeSignature": 1});
    assert!(signature_names(&help, "add"));
    assert!(!signature_names(&help, "remove"));
    let longer = json!({"signatures": [{"label": "forget(E e)"}]});
    assert!(!signature_names(&longer, "get"));
    assert!(active_parameter_is(&help, 1));
    assert!(!active_parameter_is(&help, 0));
    let top = json!({"signatures": [{"label": "f(a, b)"}], "activeParameter": 0});
    assert!(active_parameter_is(&top, 0));
    assert!(!signature_names(&Value::Null, "f"));
}

#[test]
fn a_hover_passes_when_it_names_the_type() {
    let markup = json!({"contents": {"kind": "markdown",
        "value": "```java\njava.util.List<java.lang.String> names\n```"}});
    let marked =
        json!({"contents": ["List<String> names", {"language": "java", "value": "x"}]});
    assert!(hover_contains(&markup, "java.util.List<java.lang.String>"));
    assert!(hover_contains(&marked, "java.util.List<java.lang.String>"));
    assert!(!hover_contains(&marked, "java.util.Set<java.lang.String>"));
    assert!(!hover_contains(&Value::Null, "int"));
    let print = json!({"contents": "void print(String text)"});
    assert!(!hover_contains(&print, "int"));
    assert!(hover_contains(&print, "void"));
}

/// javac prints a variable arity parameter's type as `T...`, and a
/// server may print the array it is.
#[test]
fn a_hover_on_a_variable_arity_parameter_names_its_element_type() {
    let ellipsis = json!({"contents": "String... names"});
    let array = json!({"contents": "String[] names"});
    let other = json!({"contents": "int count"});
    assert!(hover_contains(&ellipsis, "java.lang.String..."));
    assert!(hover_contains(&array, "java.lang.String..."));
    assert!(!hover_contains(&other, "java.lang.String..."));
}

#[test]
fn prepare_rename_passes_when_its_range_holds_the_identifier() {
    let identifier = Span(2, 8, 2, 13);
    assert!(rename_range_matches(&lsp_range(2, 8, 2, 13), identifier));
    let placeholder = json!({"range": lsp_range(2, 8, 2, 13), "placeholder": "count"});
    assert!(rename_range_matches(&placeholder, identifier));
    assert!(rename_range_matches(
        &json!({"defaultBehavior": true}),
        identifier
    ));
    assert!(!rename_range_matches(&lsp_range(3, 0, 3, 5), identifier));
    assert!(!rename_range_matches(&Value::Null, identifier));
}

#[test]
fn incoming_calls_pass_when_every_call_is_listed() {
    let expected = [at("/p/A.java", Span(9, 12, 9, 16))];
    let answer = json!([{"from": {"name": "main", "uri": "file:///p/A.java"},
        "fromRanges": [lsp_range(9, 12, 9, 16), lsp_range(11, 1, 11, 5)]}]);
    assert_eq!(
        incoming_calls_contain(&answer, &expected),
        Subset {
            passed: true,
            count: 2
        }
    );
    assert!(!incoming_calls_contain(&json!([]), &expected).passed);
}

#[test]
fn a_qualified_type_prints_by_its_simple_names() {
    assert_eq!(
        type_tokens("java.util.Map<java.lang.String, a.B$C>[]"),
        ["Map", "<", "String", ",", "B$C", ">", "[", "]"]
    );
    assert_eq!(bare("get(int index) : E"), "get");
}
