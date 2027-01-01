// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of the `[format]` settings.

use std::fs;

use std::num::NonZeroU16;
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;
use vlie_core::{FileStamp, Language};
use vlie_project_model::config::parse;
use vlie_project_model::{config, format::*};

fn section(toml: &str) -> FormatSection {
    parse(toml, Path::new(".vlie.toml")).unwrap().format
}

/// REQ-3313: the on-demand thresholds are Java settings with a positive
/// count.
#[test]
fn on_demand_thresholds_parse_and_reject() {
    let config = section(
        "[format]\non_demand_threshold = 5\n[format.java]\nstatic_on_demand_threshold = 3\n",
    );
    let java = config.resolve(
        Language::Java,
        Path::new("A.java"),
        FormatOverrides::default(),
    );
    assert_eq!(java.on_demand_threshold.map(NonZeroU16::get), Some(5));
    assert_eq!(
        java.static_on_demand_threshold.map(NonZeroU16::get),
        Some(3)
    );
    for key in ["on_demand_threshold", "static_on_demand_threshold"] {
        for bad in ["0", "1000", "\"5\"", "-1"] {
            let table: toml::Table = toml::from_str(&format!("{key} = {bad}")).unwrap();
            assert!(
                matches!(
                    parse_section(Some(&toml::Value::Table(table))),
                    Err(FormatConfigError::InvalidValue { .. })
                ),
                "{key} = {bad}"
            );
        }
    }
    for key in ["on_demand_threshold", "static_on_demand_threshold"] {
        let table: toml::Table = toml::from_str(&format!("[kotlin]\n{key} = 5")).unwrap();
        assert!(matches!(
            parse_section(Some(&toml::Value::Table(table))),
            Err(FormatConfigError::OtherLanguageKey { .. })
        ));
    }
}

#[test]
fn format_publication_rejects_replaced_generation_and_allows_other_readers() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first");
    let second = dir.path().join("second");
    fs::create_dir(&first).unwrap();
    fs::create_dir(&second).unwrap();
    let config = first.join(".vlie.toml");
    fs::write(&config, "[format]\nindent_width = 2").unwrap();
    fs::write(second.join(".vlie.toml"), "[format]\nindent_width = 8").unwrap();
    let configs = FormatConfigs::default();
    let (parsed_tx, parsed_rx) = std::sync::mpsc::sync_channel(1);
    let (resume_tx, resume_rx) = std::sync::mpsc::sync_channel(1);
    std::thread::scope(|scope| {
        let reader = scope.spawn(|| {
            let resume_rx = resume_rx;
            let first_load = std::cell::Cell::new(true);
            configs
                .section_with_loader(
                    &first.join("A.java"),
                    |_, _, _| {
                        let section = configs.section_for(&first.join("A.java")).unwrap();
                        assert_eq!(section.shared.indent_width, Some(3));
                    },
                    |source, path, is_user| {
                        let parsed = config::parse_loaded(source, path, is_user);
                        if first_load.replace(false) {
                            parsed_tx.send(()).unwrap();
                            resume_rx.recv().unwrap();
                        }
                        parsed
                    },
                )
                .unwrap()
        });
        parsed_rx.recv().unwrap();
        let (other_tx, other_rx) = std::sync::mpsc::sync_channel(1);
        scope.spawn(|| {
            let other_tx = other_tx;
            let section = configs.section_for(&second.join("B.kt")).unwrap();
            other_tx.send(section.shared.indent_width).unwrap();
        });
        let other = other_rx.recv_timeout(std::time::Duration::from_secs(5));
        let replacement = first.join("replacement.toml");
        fs::write(&replacement, "[format]\nindent_width = 3").unwrap();
        fs::rename(replacement, &config).unwrap();
        let (new_tx, new_rx) = std::sync::mpsc::sync_channel(1);
        scope.spawn(|| {
            let new_tx = new_tx;
            let section = configs.section_for(&first.join("A.java")).unwrap();
            new_tx.send(section.shared.indent_width).unwrap();
        });
        let newer = new_rx.recv_timeout(std::time::Duration::from_secs(5));
        resume_tx.send(()).unwrap();
        assert_eq!(other.unwrap(), Some(8));
        assert_eq!(newer.unwrap(), Some(3));
        assert_eq!(reader.join().unwrap().shared.indent_width, Some(3));
        assert_eq!(
            configs
                .section_for(&first.join("A.java"))
                .unwrap()
                .shared
                .indent_width,
            Some(3)
        );
    });
    fs::remove_file(config).unwrap();
    fs::write(dir.path().join(".vlie.toml"), "[format]\nindent_width = 6").unwrap();
    assert_eq!(
        configs
            .section_for(&first.join("A.java"))
            .unwrap()
            .shared
            .indent_width,
        Some(6)
    );
}

#[test]
fn format_publication_rechecks_malformed_and_removed_configurations() {
    let dir = tempfile::tempdir().unwrap();
    let nested = dir.path().join("nested");
    fs::create_dir(&nested).unwrap();
    let parent = dir.path().join(".vlie.toml");
    let child = nested.join(".vlie.toml");
    fs::write(&parent, "[format]\nindent_width = 8").unwrap();
    fs::write(&child, "[format]\nindent_width = 2").unwrap();
    let target = nested.join("A.kt");
    let configs = FormatConfigs::default();
    let first_load = std::cell::Cell::new(true);
    let observed = std::cell::Cell::new(None);
    let result = configs.section_with_loader(
        &target,
        |_, ignored, _| observed.set(Some(ignored)),
        |source, path, is_user| {
            let parsed = config::parse_loaded(source, path, is_user);
            if first_load.replace(false) {
                fs::write(path, "[format]\nindent_width = 999").unwrap();
            }
            parsed
        },
    );
    assert!(result.is_err());
    assert_eq!(observed.get(), Some(false));
    assert!(configs.daemon_warnings().is_empty());
    let malformed_revision = configs.cached_revision(&child).unwrap();
    fs::write(&child, "[format]\nindent_width = 1000").unwrap();
    assert!(configs.section_for(&target).is_err());
    assert_eq!(
        configs.cached_revision(&child),
        Some(malformed_revision + 1)
    );
    assert!(configs.section_for(&target).is_err());
    assert_eq!(
        configs.cached_revision(&child),
        Some(malformed_revision + 1)
    );

    fs::write(
        &child,
        "[daemon]\nenabled = false\n[format]\nindent_width = 3",
    )
    .unwrap();
    assert_eq!(
        configs.section_for(&target).unwrap().shared.indent_width,
        Some(3)
    );
    assert_eq!(configs.daemon_warnings().len(), 1);
    fs::remove_file(child).unwrap();
    assert_eq!(
        configs.section_for(&target).unwrap().shared.indent_width,
        Some(8)
    );
    assert!(configs.daemon_warnings().is_empty());
}

#[test]
fn format_publication_orders_observations_before_unlocked_callbacks() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join(".vlie.toml");
    let target = dir.path().join("A.java");
    fs::write(&config, "[daemon]\nenabled = false").unwrap();
    let configs = FormatConfigs::default();
    let (observed_tx, observed_rx) = std::sync::mpsc::sync_channel(1);
    let (resume_tx, resume_rx) = std::sync::mpsc::sync_channel(1);
    std::thread::scope(|scope| {
        let old = scope.spawn(|| {
            let resume_rx = resume_rx;
            configs
                .section_for_observing(&target, |_, ignored, order| {
                    assert!(ignored);
                    observed_tx.send(order).unwrap();
                    resume_rx.recv().unwrap();
                })
                .unwrap()
        });
        let old_order = observed_rx.recv().unwrap();
        fs::write(&config, "[format]\nindent_width = 2").unwrap();
        let (new_tx, new_rx) = std::sync::mpsc::sync_channel(1);
        scope.spawn(|| {
            let new_tx = new_tx;
            configs
                .section_for_observing(&target, |_, ignored, order| {
                    assert!(!ignored);
                    new_tx.send(order).unwrap();
                })
                .unwrap();
        });
        let newer = new_rx.recv_timeout(std::time::Duration::from_secs(5));
        resume_tx.send(()).unwrap();
        old.join().unwrap();
        assert!(newer.unwrap() > old_order);
    });
}

#[test]
fn format_publication_reuses_recent_content_without_reparsing() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(".vlie.toml"), "[format]\nindent_width = 2").unwrap();
    let target = dir.path().join("A.java");
    let configs = FormatConfigs::default();
    let parses = std::cell::Cell::new(0);
    let mut previous = None;
    for _ in 0..2 {
        let section = configs
            .section_with_loader(
                &target,
                |_, _, _| {},
                |content, path, is_user| {
                    parses.set(parses.get() + 1);
                    config::parse_loaded(content, path, is_user)
                },
            )
            .unwrap();
        assert_eq!(section.shared.indent_width, Some(2));
        if let Some(previous) = previous.as_ref() {
            assert!(Arc::ptr_eq(previous, &section));
        }
        previous = Some(section);
    }
    assert_eq!(parses.get(), 1);
    let path = dir.path().join(".vlie.toml");
    assert_eq!(configs.cached_revision(&path), Some(1));
}

#[cfg(unix)]
#[test]
fn format_publication_settled_stamp_hit_and_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".vlie.toml");
    let target = dir.path().join("A.java");
    fs::write(&path, "[format]\nindent_width = 2").unwrap();
    let configs = FormatConfigs::default();
    let now = || SystemTime::now() + FileStamp::SETTLE * 2;
    let first_load = std::cell::Cell::new(true);
    let parses = std::cell::Cell::new(0);
    let section = configs
        .section_with_clock(
            &target,
            |_, _, _| {},
            |content, config, is_user| {
                parses.set(parses.get() + 1);
                let parsed = config::parse_loaded(content, config, is_user);
                if first_load.replace(false) {
                    let replacement = dir.path().join("replacement.toml");
                    fs::write(&replacement, "[format]\nindent_width = 3").unwrap();
                    fs::rename(replacement, config).unwrap();
                }
                parsed
            },
            now,
        )
        .unwrap();
    assert_eq!(section.shared.indent_width, Some(3));
    assert!(configs.has_settled_stamp(&path));
    let clock_reads = std::cell::Cell::new(0);
    let hit = configs
        .section_with_clock(
            &target,
            |_, _, _| {},
            |_, _, _| panic!("settled cache hit must not parse"),
            || {
                clock_reads.set(clock_reads.get() + 1);
                now()
            },
        )
        .unwrap();
    assert_eq!(
        clock_reads.get(),
        1,
        "settled hit bypasses validation reads"
    );
    assert!(Arc::ptr_eq(&section, &hit));
    assert_eq!(parses.get(), 2);
}

#[test]
fn format_publication_concurrent_equal_content_reuses_winner() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".vlie.toml");
    fs::write(&path, "[format]\nindent_width = 2").unwrap();
    let target = dir.path().join("A.java");
    let configs = FormatConfigs::default();
    let parsed = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let read = || {
            configs
                .section_with_clock(
                    &target,
                    |_, _, _| {},
                    |content, path, is_user| {
                        let result = config::parse_loaded(content, path, is_user);
                        parsed.wait();
                        result
                    },
                    || SystemTime::UNIX_EPOCH,
                )
                .unwrap()
        };
        let first = scope.spawn(read);
        let second = scope.spawn(read);
        assert!(Arc::ptr_eq(&first.join().unwrap(), &second.join().unwrap()));
    });
    assert_eq!(configs.cached_revision(&path), Some(1));
}
