// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use vlie_bench_harness::facts::Facts;
use vlie_bench_harness::facts::positions::{Category, Expected, Location, Site};
use vlie_bench_harness::facts::schema::{Pos, Span};

/// `p.Base` in `A.java` declares a constructor, `run` and `toString`;
/// `p.Sub` in `B.java` overrides `run`; `C.java`, in another package,
/// imports `Base` and uses each.
const FAMILY: &str = r#"{"k":"file","file":"A.java","module":":","compilation":"main","lines":9,"chars":90}
{"k":"decl","file":"A.java","kind":"class","name":"Base","owner":"p","sym":"p.Base","name_range":[1,13,1,17],"range":[1,0,8,1],"access":"public","static":false,"top":true}
{"k":"decl","file":"A.java","kind":"constructor","name":"Base","owner":"p.Base","sym":"p.Base#<init>()","name_range":[2,11,2,15],"range":[2,4,2,20],"access":"public","static":false,"top":false}
{"k":"decl","file":"A.java","kind":"method","name":"run","owner":"p.Base","sym":"p.Base#run()","name_range":[3,16,3,19],"range":[3,4,3,24],"access":"public","static":false,"top":false,"type":"void"}
{"k":"decl","file":"A.java","kind":"method","name":"toString","owner":"p.Base","sym":"p.Base#toString()","name_range":[4,18,4,26],"range":[4,4,4,40],"access":"public","static":false,"top":false,"type":"java.lang.String","overrides":true,"overridden":[{"sym":"java.lang.Object#toString()","origin":"jdk"}]}
{"k":"file","file":"B.java","module":":","compilation":"main","lines":4,"chars":60}
{"k":"decl","file":"B.java","kind":"method","name":"run","owner":"p.Sub","sym":"p.Sub#run()","name_range":[2,16,2,19],"range":[2,4,2,24],"access":"public","static":false,"top":false,"type":"void","overrides":true,"overridden":[{"sym":"p.Base#run()","origin":"source"}]}
{"k":"file","file":"C.java","module":":","compilation":"main","lines":9,"chars":120}
{"k":"import","file":"C.java","name":"p.Base","static":false,"range":[1,9,1,13],"sym":"p.Base","types":[{"sym":"p.Base","range":[1,9,1,13]}]}
{"k":"ref","file":"C.java","range":[4,8,4,12],"name":"Base","sym":"p.Base","target_kind":"class","origin":"source","target_file":"A.java","class":"p.Base","qualified":false,"ctx":"other"}
{"k":"ref","file":"C.java","range":[5,10,5,13],"name":"run","sym":"p.Base#run()","target_kind":"method","origin":"source","target_file":"A.java","class":"p.Base","type":"void","qualified":true,"ctx":"other"}
{"k":"ref","file":"C.java","range":[6,10,6,13],"name":"run","sym":"p.Sub#run()","target_kind":"method","origin":"source","target_file":"B.java","class":"p.Sub","type":"void","qualified":true,"ctx":"other"}
{"k":"ref","file":"C.java","range":[7,10,7,18],"name":"toString","sym":"p.Base#toString()","target_kind":"method","origin":"source","target_file":"A.java","class":"p.Base","type":"java.lang.String","qualified":true,"ctx":"other"}
{"k":"summary","project":"p","jdk":"25","files":3,"compilations":1,"errors":0,"unresolved":0,"max_unresolved":0}"#;

fn facts() -> Facts {
    Facts::parse(Path::new("/p"), FAMILY).unwrap()
}

fn at(file: &str, range: Span) -> Location {
    Location {
        file: PathBuf::from("/p").join(file),
        range,
    }
}

fn expected(site: &Site) -> Vec<Location> {
    let Expected::Target(target) = &site.expected else {
        panic!("{site:?}")
    };
    target.occurrences.clone()
}

/// SPC-0360 refuses to rename a method that overrides a library method,
/// which must keep the library's name, so no site names one.
#[test]
fn a_rename_picks_no_method_overriding_a_library_method() {
    let facts = facts();
    for category in [Category::PublicMember, Category::DeclarationName] {
        let sites = facts.rename_positions(category, usize::MAX);
        assert!(!sites.is_empty(), "{category:?}");
        for site in &sites {
            let named = expected(site)
                .iter()
                .any(|o| o.range == Span(4, 18, 4, 26) || o.range == Span(7, 10, 7, 18));
            assert!(!named, "{category:?} picked toString: {site:?}");
        }
    }
}

/// A method's rename renames its whole override family: each
/// declaration and every reference to any of them.
#[test]
fn a_method_rename_expects_its_whole_override_family() {
    let facts = facts();
    let family = vec![
        at("A.java", Span(3, 16, 3, 19)),
        at("B.java", Span(2, 16, 2, 19)),
        at("C.java", Span(5, 10, 5, 13)),
        at("C.java", Span(6, 10, 6, 13)),
    ];
    let sites = facts.rename_positions(Category::PublicMember, usize::MAX);
    let positions: Vec<Pos> = sites.iter().map(|s| s.position).collect();
    assert_eq!(positions, [Pos(5, 10), Pos(6, 10)]);
    for site in &sites {
        assert_eq!(expected(site), family, "{site:?}");
    }
}

/// A type's rename renames its imports and its constructors' names too.
#[test]
fn a_type_rename_expects_its_imports_and_constructors() {
    let facts = facts();
    let sites = facts.rename_positions(Category::DeclarationName, usize::MAX);
    let base = sites.iter().find(|s| s.position == Pos(1, 13)).unwrap();
    assert_eq!(
        expected(base),
        [
            at("A.java", Span(1, 13, 1, 17)),
            at("A.java", Span(2, 11, 2, 15)),
            at("C.java", Span(1, 9, 1, 13)),
            at("C.java", Span(4, 8, 4, 12)),
        ]
    );
}
