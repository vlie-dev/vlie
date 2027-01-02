// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use vlie_bench_harness::facts::Facts;
use vlie_bench_harness::facts::documents::simple_type_name;
use vlie_bench_harness::facts::positions::{Expected, Location, Site, Target};
use vlie_bench_harness::facts::schema::{Pos, Span};

/// `m(int p)` declares `x` on line 2, `inner` in an `if` block on lines
/// 3 to 6, an implicit lambda parameter `e` on line 7 and `y` on line 8,
/// and stops on line 9, where `x` is used.
const STOPPED: &str = r#"{"k":"decl","file":"A.java","kind":"method","name":"m","owner":"p.A","sym":"p.A#m(int)","name_range":[1,9,1,10],"range":[1,4,12,5],"access":"package","static":false,"top":false,"type":"void"}
{"k":"block","file":"A.java","kind":"method","range":[1,30,12,5],"head":[1,4]}
{"k":"block","file":"A.java","kind":"block","range":[3,20,6,9],"head":[3,8]}
{"k":"decl","file":"A.java","kind":"param","name":"p","owner":"p.A#m(int)","sym":"local:A.java:1:15","name_range":[1,15,1,16],"range":[1,11,1,16],"access":"package","static":false,"top":false,"type":"int"}
{"k":"decl","file":"A.java","kind":"local","name":"x","owner":"p.A#m(int)","sym":"local:A.java:2:12","name_range":[2,12,2,13],"range":[2,8,2,18],"access":"package","static":false,"top":false,"type":"int"}
{"k":"decl","file":"A.java","kind":"local","name":"inner","owner":"p.A#m(int)","sym":"local:A.java:4:16","name_range":[4,16,4,21],"range":[4,12,4,26],"access":"package","static":false,"top":false,"type":"int"}
{"k":"decl","file":"A.java","kind":"lambda_param","name":"e","owner":"p.A#m(int)","sym":"local:A.java:7:20","name_range":[7,20,7,21],"range":[7,20,7,21],"access":"package","static":false,"top":false,"type":"int"}
{"k":"decl","file":"A.java","kind":"local","name":"y","owner":"p.A#m(int)","sym":"local:A.java:8:12","name_range":[8,12,8,13],"range":[8,8,8,18],"access":"package","static":false,"top":false,"type":"int"}
{"k":"ref","file":"A.java","range":[5,12,5,17],"name":"inner","sym":"local:A.java:4:16","target_kind":"local","origin":"source","target_file":"A.java","qualified":false,"ctx":"other"}
{"k":"ref","file":"A.java","range":[5,20,5,21],"name":"x","sym":"local:A.java:2:12","target_kind":"local","origin":"source","target_file":"A.java","qualified":false,"ctx":"other"}
{"k":"ref","file":"A.java","range":[7,25,7,26],"name":"e","sym":"local:A.java:7:20","target_kind":"local","origin":"source","target_file":"A.java","qualified":false,"ctx":"other"}
{"k":"ref","file":"A.java","range":[7,29,7,30],"name":"p","sym":"local:A.java:1:15","target_kind":"local","origin":"source","target_file":"A.java","qualified":false,"ctx":"other"}
{"k":"ref","file":"A.java","range":[9,8,9,9],"name":"x","sym":"local:A.java:2:12","target_kind":"local","origin":"source","target_file":"A.java","qualified":false,"ctx":"other"}
{"k":"ref","file":"A.java","range":[9,12,9,13],"name":"y","sym":"local:A.java:8:12","target_kind":"local","origin":"source","target_file":"A.java","qualified":false,"ctx":"other"}
{"k":"ref","file":"A.java","range":[10,8,10,9],"name":"y","sym":"local:A.java:8:12","target_kind":"local","origin":"source","target_file":"A.java","qualified":false,"ctx":"other"}
{"k":"summary","project":"p","jdk":"25","files":1,"compilations":1,"errors":0,"unresolved":0,"max_unresolved":0}"#;

/// REQ-4006, REQ-9853: stopped on one line, an inline-value request
/// expects the method's locals and parameters referenced up to that
/// line, declared before it and in scope there: not `inner`, whose block
/// has closed, nor the lambda's `e`, nor what is used after the stop.
#[test]
fn inline_values_expect_the_names_visible_at_the_stop() {
    let facts = Facts::parse(Path::new("/p"), STOPPED).unwrap();
    let x = Location {
        file: PathBuf::from("/p/A.java"),
        range: Span(2, 12, 2, 13),
    };
    let site = Site {
        file: PathBuf::from("/p/A.java"),
        position: Pos(9, 8),
        expected: Expected::Target(Target {
            name: "x".into(),
            location: Some(x.clone()),
            class_name: None,
            type_text: Some("int".into()),
            occurrences: vec![x],
        }),
    };
    assert_eq!(facts.inline_value_names(&site, 0..15), ["p", "x", "y"]);
    assert_eq!(facts.inline_value_names(&site, 9..15), ["x", "y"]);
}

#[test]
fn a_type_prints_by_its_simple_name_without_arguments() {
    assert_eq!(
        simple_type_name("java.util.ArrayList<shapes.Shape>"),
        "ArrayList"
    );
    assert_eq!(simple_type_name("int[]"), "int");
    assert_eq!(
        simple_type_name("<anonymous java.lang.Runnable>"),
        "Runnable"
    );
    assert_eq!(simple_type_name("double"), "double");
}
