// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use anyhow::Result;
    use std::path::Path;
    use vlie_test_mocks::xtask_external::MemoryTree;
    use vlie_xtask_release::release::pgo_train::sources::*;

    #[test]
    fn words_skips_comments_imports_and_keywords_and_counts_utf16() {
        let text = "\
package demo;
import foo.bar();
/* start comment
   hiddenCall();
*/
class A {
    void f() {
        return(1);
        while(true) {}
        String s = \"😀\"; alpha();
        beta.call();
        gamma();
    }
}
";
        let source = Source::new(Path::new("/root"), "src/A.java".to_owned(), text.to_owned());
        let words = source.words(2);
        assert_eq!(words.len(), 2);
        assert_eq!(words[0].1, "alpha");
        assert_eq!(words[0].0.line, 9);
        // UTF-16 length of `        String s = "😀"; ` is 25 (emoji is 2 code units), +1 = 26.
        assert_eq!(words[0].0.character, 26);
        assert_eq!(words[1].1, "beta");
        assert_eq!(words[1].0.line, 10);
    }

    #[test]
    fn first_per_language_preserves_reverse_dedup_order() {
        let files = vec![
            Source::new(Path::new("/root"), "A.java".to_owned(), String::new()),
            Source::new(Path::new("/root"), "B.java".to_owned(), String::new()),
            Source::new(Path::new("/root"), "C.kt".to_owned(), String::new()),
            Source::new(Path::new("/root"), "D.kt".to_owned(), String::new()),
        ];
        let picked: Vec<&str> = first_per_language(&files)
            .into_iter()
            .map(|s| s.name.as_str())
            .collect();
        assert_eq!(picked, vec!["C.kt", "A.java"]);
    }

    #[test]
    fn normalize_newlines_handles_lf_crlf_and_lone_cr() {
        let lf = "class A {\n    void run() {\n        alpha();\n    }\n}\n";
        let crlf = lf.replace('\n', "\r\n");
        let cr = lf.replace('\n', "\r");
        let root = Path::new("/root");
        let source = |text: &str| {
            sources(root, ["src/A.java"], |_| Ok(text.to_owned()))
                .unwrap()
                .remove(0)
        };
        let from_lf = source(lf);
        let from_crlf = source(&crlf);
        let from_cr = source(&cr);
        assert_eq!(from_lf.text, lf);
        assert_eq!(from_crlf.text, lf);
        assert_eq!(from_cr.text, lf);
        assert_eq!(from_lf.lines, from_crlf.lines);
        assert_eq!(from_lf.lines, from_cr.lines);
        assert_eq!(from_lf.words(4), from_crlf.words(4));
        assert_eq!(from_lf.words(4), from_cr.words(4));
        assert_eq!(from_lf.path, root.join("src").join("A.java"));
    }

    fn lines_with_ending(count: usize, sep: &str) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        for i in 0..count {
            let _ = write!(out, "call{i}();{sep}");
        }
        out
    }

    #[test]
    fn sources_ranks_competing_files_with_tie_break_filters_and_line_endings() -> Result<()> {
        let root = Path::new("proj");
        let mut tree = MemoryTree::default();
        let candidates = [
            // Competing Java and Kotlin files with all line ending forms.
            ("pkg/Closest.java", 398, "\r"),
            ("pkg/TieA.java", 390, "\r\n"),
            ("pkg/TieB.java", 410, "\n"),
            ("pkg/Far.java", 50, "\n"),
            ("pkg/MyTest.java", 400, "\n"),
            ("pkg/SampleApp.java", 400, "\n"),
            ("pkg/EXAMPLE.java", 400, "\n"),
            ("pkg/BenchmarkRunner.java", 400, "\n"),
            ("pkg/First.kt", 401, "\r"),
            ("pkg/Second.kt", 395, "\n"),
            ("pkg/Third.kt", 10, "\n"),
        ];
        for (name, count, ending) in candidates {
            tree.write(&root.join(name), lines_with_ending(count, ending));
        }
        // A missing and an undecodable tracked file both have to be skipped.
        let names = candidates
            .into_iter()
            .rev()
            .map(|(name, _, _)| name)
            .chain(["pkg/BadUtf8.java", "pkg/Deleted.kt", ""]);
        let chosen = sources(root, names, |path| {
            if path.ends_with("BadUtf8.java") {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            tree.read(path)
        })?;
        let names: Vec<&str> = chosen.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "pkg/Closest.java",
                "pkg/TieA.java",
                "pkg/First.kt",
                "pkg/Second.kt",
            ]
        );
        assert!(!chosen[0].text.contains('\r'));
        assert!(!chosen[1].text.contains('\r'));
        assert!(!chosen[2].text.contains('\r'));
        assert_eq!(chosen[0].path, root.join("pkg").join("Closest.java"));
        Ok(())
    }

    #[test]
    fn sources_fails_when_no_eligible_sources_exist() -> Result<()> {
        let root = Path::new("emptyproj");
        let mut tree = MemoryTree::default();
        tree.write(&root.join("OnlyTest.java"), "class OnlyTest {}\n");
        let err = sources(root, ["OnlyTest.java"], |path| tree.read(path)).unwrap_err();
        assert!(
            err.to_string()
                .contains("emptyproj has no source file to work on"),
            "{err:#}"
        );
        Ok(())
    }
}

#[test]
fn a_request_for_zero_identifier_positions_returns_an_empty_selection() {
    use std::path::Path;
    use vlie_xtask_release::release::pgo_train::sources::Source;

    let source = Source::new(
        Path::new("project"),
        "Example.kt".to_owned(),
        "alpha();\nbeta();".to_owned(),
    );
    assert!(source.words(0).is_empty());
    assert_eq!(source.words(5).len(), 2);
    assert_eq!(source.language, "kotlin");
}

#[test]
fn tracked_source_discovery_stops_on_bad_git_results_and_deduplicates_names() {
    use crate::ports::{ScriptedCommands, output};
    use std::path::Path;
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_xtask_release::release::pgo_train::{TIMEOUT, sources::tracked_sources_with};

    let mut files = MemoryFileSystem::default();
    files.put_file("/project/A.java", "class A {}\n");
    files.put_file("/project/B.kt", "class B\n");
    files.put_file("/other.java", "outside");
    let root = Path::new("/project");
    let mut commands = ScriptedCommands::new([output(
        0,
        b"A.java\0A.java\0B.kt\0../other.java\0/other.java\0",
        "",
    )]);
    let sources = tracked_sources_with(&files, &mut commands, root).unwrap();
    assert_eq!(
        sources
            .iter()
            .map(|source| source.name.as_str())
            .collect::<Vec<_>>(),
        ["A.java", "B.kt"]
    );
    assert_eq!(
        commands.calls()[0].args,
        ["-C", "/project", "ls-files", "-z", "*.java", "*.kt"]
    );
    assert_eq!(commands.calls()[0].timeout, Some(TIMEOUT));
    for result in [
        output(1, "", "git failed"),
        output(0, [0xff], ""),
        output(0, "A.java", ""),
        output(0, "", ""),
        Err(anyhow::anyhow!("git absent")),
    ] {
        assert!(tracked_sources_with(&files, &mut ScriptedCommands::new([result]), root).is_err());
    }
}
