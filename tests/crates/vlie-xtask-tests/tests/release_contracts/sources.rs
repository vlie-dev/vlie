// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use anyhow::Result;
    use std::{fs, path::Path, process::Command};
    use vlie_xtask_core::universal_newlines;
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
        assert_eq!(universal_newlines(lf), lf);
        assert_eq!(universal_newlines(&crlf), lf);
        assert_eq!(universal_newlines(&cr), lf);

        let root = Path::new("/root");
        let from_lf = Source::new(root, "src/A.java".to_owned(), universal_newlines(lf));
        let from_crlf = Source::new(root, "src/A.java".to_owned(), universal_newlines(&crlf));
        let from_cr = Source::new(root, "src/A.java".to_owned(), universal_newlines(&cr));
        assert_eq!(from_lf.lines, from_crlf.lines);
        assert_eq!(from_lf.lines, from_cr.lines);
        assert_eq!(from_lf.words(4), from_crlf.words(4));
        assert_eq!(from_lf.words(4), from_cr.words(4));
        assert_eq!(from_lf.path, root.join("src").join("A.java"));
    }

    fn git_init_and_add(root: &Path) -> Result<()> {
        assert!(
            Command::new("git")
                .args(["init", "-q", "--template="])
                .arg(root)
                .status()?
                .success()
        );
        assert!(
            Command::new("git")
                .arg("-C")
                .arg(root)
                .args(["add", "."])
                .status()?
                .success()
        );
        Ok(())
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
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("proj");
        let pkg = root.join("pkg");
        fs::create_dir_all(&pkg)?;

        // Competing Java files using CR, CRLF, and LF line endings.
        fs::write(pkg.join("Closest.java"), lines_with_ending(398, "\r"))?;
        fs::write(pkg.join("TieA.java"), lines_with_ending(390, "\r\n"))?;
        fs::write(pkg.join("TieB.java"), lines_with_ending(410, "\n"))?;
        fs::write(pkg.join("Far.java"), lines_with_ending(50, "\n"))?;

        // Ignored categories (case-insensitive) at exact 400 lines.
        for ignored in [
            "MyTest.java",
            "SampleApp.java",
            "EXAMPLE.java",
            "BenchmarkRunner.java",
        ] {
            fs::write(pkg.join(ignored), lines_with_ending(400, "\n"))?;
        }

        // Invalid UTF-8 file must be skipped rather than failing selection.
        fs::write(pkg.join("BadUtf8.java"), [0xff, 0xfe, b'\n'])?;

        // Competing Kotlin files with lone CR and LF endings.
        fs::write(pkg.join("First.kt"), lines_with_ending(401, "\r"))?;
        fs::write(pkg.join("Second.kt"), lines_with_ending(395, "\n"))?;
        fs::write(pkg.join("Third.kt"), lines_with_ending(10, "\n"))?;

        git_init_and_add(&root)?;

        let chosen = sources(&root)?;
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
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("emptyproj");
        fs::create_dir_all(&root)?;
        fs::write(root.join("OnlyTest.java"), "class OnlyTest {}\n")?;
        git_init_and_add(&root)?;

        let err = sources(&root).unwrap_err();
        assert!(
            err.to_string()
                .contains("emptyproj has no source file to work on"),
            "{err:#}"
        );
        Ok(())
    }
}
