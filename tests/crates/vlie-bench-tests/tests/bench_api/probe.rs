// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::time::Duration;
use vlie_bench::bench::probe::{
    PROBES, ProbeLanguage, clear_dir, dir_bytes, language_for, parse_peak_rss, parse_secs, select,
    select_with,
};

#[test]
fn selection_includes_kotlin_and_mixed_probes_with_languages() {
    let root = tempfile::tempdir().unwrap();
    for probe in PROBES {
        std::fs::create_dir_all(
            root.path()
                .join("tests/.cache/check-corpus")
                .join(probe.name),
        )
        .unwrap();
    }
    let selected = select(root.path(), None).unwrap();
    assert_eq!(selected.len(), PROBES.len());
    for (project, probe) in selected.iter().zip(PROBES) {
        assert!(
            vlie_real_project_corpus::projects::all().any(|entry| entry.name == probe.name),
            "{} is missing from the corpus catalog",
            probe.name
        );
        assert_eq!(project.name, probe.name);
        assert_eq!(project.language, language_for(probe.name), "{}", probe.name);
    }
    for (name, language) in [
        ("pmd", ProbeLanguage::Mixed),
        ("hamkrest", ProbeLanguage::Kotlin),
        ("disruptor", ProbeLanguage::Java),
    ] {
        let single = select(root.path(), Some(name)).unwrap();
        assert_eq!(single[0].language, Some(language), "{name}");
    }
}

#[test]
fn cache_removal_handles_missing_and_invalid_directories() {
    let temp = tempfile::tempdir().unwrap();
    let cache = temp.path().join("stubs");
    assert!(clear_dir(&cache).is_ok());
    std::fs::write(&cache, "not a directory").unwrap();
    assert!(clear_dir(&cache).is_err());
    std::fs::remove_file(&cache).unwrap();
    std::fs::create_dir(&cache).unwrap();
    assert!(clear_dir(&cache).is_ok());
    assert!(!cache.exists());
}

/// A cache that can't be read isn't an empty one.
#[test]
fn a_directory_s_size_is_its_files_and_an_unreadable_one_fails() {
    let temp = tempfile::tempdir().unwrap();
    let cache = temp.path().join("stubs");
    assert_eq!(dir_bytes(&cache).unwrap(), 0);
    std::fs::create_dir_all(cache.join("nested")).unwrap();
    std::fs::write(cache.join("a"), "12345").unwrap();
    std::fs::write(cache.join("nested/b"), "678").unwrap();
    assert_eq!(dir_bytes(&cache).unwrap(), 8);
    // Windows reports a path through a file as one that doesn't exist.
    #[cfg(unix)]
    assert!(dir_bytes(&cache.join("a/nested")).is_err());
}

#[test]
fn peak_rss_reads_bsd_bytes_and_gnu_kbytes() {
    assert_eq!(
        parse_peak_rss("  104857600  maximum resident set size\n"),
        Some(104_857_600)
    );
    assert_eq!(
        parse_peak_rss("\tMaximum resident set size (kbytes): 2048\n"),
        Some(2048 * 1024)
    );
    assert_eq!(parse_peak_rss("nothing here"), None);
    assert_eq!(
        parse_peak_rss(&format!(
            "\tMaximum resident set size (kbytes): {}\n",
            u64::MAX
        )),
        None
    );
}

#[test]
fn parse_secs_rejects_overflowing_durations() {
    assert_eq!(parse_secs("1.250s"), Some(Duration::from_millis(1250)));
    assert_eq!(parse_secs(&"9".repeat(400)), None);
    assert_eq!(parse_secs("abc"), None);
}

#[test]
fn clear_dir_ignores_missing_and_removes_existing() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = tmp.path().join("stubs");
    assert!(clear_dir(&cache).is_ok());
    std::fs::create_dir(&cache).unwrap();
    std::fs::write(cache.join("entry"), "data").unwrap();
    assert!(clear_dir(&cache).is_ok());
    assert!(!cache.exists());

    // A regular file is not a directory, so remove_dir_all returns a
    // non-NotFound IO error that must be propagated.
    let file = tmp.path().join("not-a-dir");
    std::fs::write(&file, "data").unwrap();
    let error = clear_dir(&file).unwrap_err();
    assert!(
        format!("{error:#}").contains("clearing stub cache"),
        "{error:#}"
    );
}

#[test]
fn select_fails_on_missing_input_and_allows_partial_default_probe_set() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(select(tmp.path(), None).is_err());
    assert!(select(tmp.path(), Some("disruptor")).is_err());

    let disruptor = tmp.path().join("tests/.cache/check-corpus/disruptor");
    std::fs::create_dir_all(&disruptor).unwrap();
    let partial = select(tmp.path(), None).unwrap();
    assert_eq!(partial.len(), 1);
    assert_eq!(partial[0].name, "disruptor");
    assert!(select(tmp.path(), Some("hikaricp")).is_err());
}

#[test]
fn a_selection_keeps_what_is_downloaded_and_notes_the_rest() {
    let downloaded = |dir: &Path| dir.ends_with("vavr") || dir.ends_with("unlisted");
    let (present, skipped) = select_with(Path::new("/w"), None, PROBES.iter(), downloaded);
    assert_eq!(present.len(), 1);
    assert_eq!(
        present[0].dir,
        Path::new("/w/tests/.cache/check-corpus/vavr")
    );
    assert_eq!(skipped.len(), PROBES.len() - 1);
    assert!(
        skipped[0].starts_with("skipping disruptor — not downloaded"),
        "{skipped:?}"
    );

    let (present, skipped) =
        select_with(Path::new("/w"), Some("unlisted"), PROBES.iter(), downloaded);
    assert_eq!(present[0].question, "outside the probe set");
    assert!(present[0].expect_movement);
    assert_eq!(present[0].language, None);
    assert!(skipped.is_empty());

    // A named falsification probe keeps its question and expectation.
    let (present, _) = select_with(Path::new("/w"), Some("hikaricp"), PROBES.iter(), |_| true);
    assert!(!present[0].expect_movement);
    assert!(present[0].question.starts_with("classpath-heavy"));
}

#[test]
fn only_the_first_peak_line_is_read_and_one_without_a_number_gives_none() {
    for (stderr, peak) in [
        (
            "maximum resident set size\n5 maximum resident set size\n",
            None,
        ),
        (
            "5  Maximum Resident Set Size\n9 maximum resident set size\n",
            Some(5),
        ),
    ] {
        assert_eq!(parse_peak_rss(stderr), peak, "{stderr:?}");
    }
}

#[test]
fn seconds_are_the_leading_decimal_number() {
    for (text, expected) in [
        ("2s = x", Some(Duration::from_secs(2))),
        ("0.5", Some(Duration::from_millis(500))),
        ("", None),
        ("1.2.3", None),
        ("-1", None),
    ] {
        assert_eq!(parse_secs(text), expected, "{text:?}");
    }
}
