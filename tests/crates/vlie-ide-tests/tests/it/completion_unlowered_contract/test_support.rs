// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fixtures the structural fallback's tests share: a tracker class modeled
//! on HikariCP's Micrometer tracker, with and without a JDK, and typing into
//! an open document one keystroke or one edit at a time.

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_salsa::SourceFile;
use vlie_test_mocks::TestDb;

use super::labels;
use vlie_ide_completion::completion::{CompletionKind, Completions};

/// Whether the JDK's classes are on the classpath of a test database.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Jdk {
    Absent,
    Present,
}

/// How a test types text into an open document.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Typing {
    /// One character per edit, each incrementally reparsed.
    PerKeystroke,
    /// The whole text in one edit.
    SingleEdit,
}

/// The runs a test repeats for the JDK: always without it, and with it
/// where this machine has one. A machine without one fails the run under
/// `CI` and skips the run with it elsewhere.
pub(super) fn jdk_modes() -> Vec<Jdk> {
    let found = vlie_binary_archives::detect_jdk().path().is_some();
    if vlie_test_support::lacks("a JDK", found) {
        vec![Jdk::Absent]
    } else {
        vec![Jdk::Absent, Jdk::Present]
    }
}

/// Configure the test classpath for the selected JDK mode.
pub(super) fn set_jdk(db: &mut TestDb, jdk: Jdk) {
    if jdk == Jdk::Absent {
        return;
    }
    let image = vlie_binary_archives::detect_jdk()
        .path()
        .expect("a JDK, which `jdk_modes` found")
        .to_path_buf();
    let jars: Arc<[vlie_salsa::JarEntry]> =
        Arc::from(vec![vlie_salsa::JarEntry::new(image, [0x71u8; 16])]);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
}

const TRACKER_SUPPORT_FILES: &[(&str, &str)] = &[
    (
        "src/com/zaxxer/hikari/metrics/IMetricsTracker.java",
        "package com.zaxxer.hikari.metrics;\n\
         public interface IMetricsTracker {\n\
             void recordConnectionAcquiredNanos(long elapsedAcquiredNanos);\n\
             default void close() {}\n\
         }\n",
    ),
    (
        "src/com/zaxxer/hikari/pool/PoolEntry.java",
        "package com.zaxxer.hikari.pool;\n\
         public final class PoolEntry {}\n",
    ),
    (
        "src/io/micrometer/core/instrument/Gauge.java",
        "package io.micrometer.core.instrument;\n\
         public interface Gauge {\n\
             double value();\n\
         }\n",
    ),
    (
        "src/io/micrometer/core/instrument/Timer.java",
        "package io.micrometer.core.instrument;\n\
         public interface Timer {\n\
             void record(long amount);\n\
         }\n",
    ),
    (
        "src/com/zaxxer/hikari/metrics/micrometer/BaseTracker.java",
        "package com.zaxxer.hikari.metrics.micrometer;\n\
         public class BaseTracker {\n\
             protected void trackBase() {}\n\
         }\n",
    ),
];

const TRACKER_SOURCE: &str = "\
package com.zaxxer.hikari.metrics.micrometer;

import com.zaxxer.hikari.metrics.IMetricsTracker;
import io.micrometer.core.instrument.Gauge;
import io.micrometer.core.instrument.Timer;

public class MicrometerMetricsTracker extends BaseTracker implements IMetricsTracker {
    private final Timer connectionObtainTimer;
    private final Gauge totalConnectionGauge;
    private int interval;

    MicrometerMetricsTracker(Timer timer, Gauge gauge) {
        /*CTOR_BEFORE_THIS*/
        this.connectionObtainTimer = timer;
        /*CTOR_BEFORE_FINAL*/
        totalConnectionGauge = gauge;
    }

    MicrometerMetricsTracker() {
        /*CTOR_BEFORE_DELEGATION*/
        this(null, null);
    }

    @Override
    public void recordConnectionAcquiredNanos(final long elapsedAcquiredNanos) {
        /*METHOD_BEFORE_CALL*/
        connectionObtainTimer.record(elapsedAcquiredNanos);
        /*METHOD_END*/
    }

    void extraCases(Timer localTimer) {
        /*BEFORE_SUPER*/
        super.trackBase();
        /*BEFORE_LOCAL_CLASS*/
        class Local {}
        /*KEYWORD_PREFIX*/
    }

    void newMetric() {}
    void format() {}
    void thisMetric() {}
    void superMetric() {}
    void classify() {}
}
";

pub(super) fn setup_tracker_db(jdk: Jdk) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    for &(path, content) in TRACKER_SUPPORT_FILES {
        db.add_file_at(path, content, Language::Java);
    }
    let (file, _) = db.add_file_at(
        "src/com/zaxxer/hikari/metrics/micrometer/MicrometerMetricsTracker.java",
        TRACKER_SOURCE,
        Language::Java,
    );
    set_jdk(&mut db, jdk);
    db.seal_workspace();
    // Warm the initial parse so subsequent edits exercise incremental reparse.
    let _ = vlie_parse_queries::queries::full_cst(db.db(), file);
    let _ = vlie_parse_queries::queries::diet_cst(db.db(), file);
    (db, file)
}

/// Type `typed` after `marker` inside `file` through `edit_open_document`,
/// returning the cursor offset right after `typed`.
pub(super) fn type_at(
    db: &mut TestDb,
    file: SourceFile,
    marker: &str,
    typed: &str,
    typing: Typing,
) -> TextSize {
    let text = file.content(db.db()).clone();
    let start = text.find(marker).unwrap() + marker.len();
    let mut offset = start;
    let pieces: Vec<String> = match typing {
        Typing::PerKeystroke => typed.chars().map(String::from).collect(),
        Typing::SingleEdit => vec![typed.to_owned()],
    };
    for piece in pieces {
        let edit = vlie_parse_queries::TextEdit::new(
            TextRange::empty(TextSize::from(offset as u32)),
            piece.as_str(),
        );
        vlie_parse_queries::queries::edit_open_document(db.db_mut(), file, &edit);
        offset += piece.len();
    }
    TextSize::from(offset as u32)
}

pub(super) fn assert_tracker_members_only(found: &Completions, label: &str, jdk: Jdk) {
    let names = labels(found);
    for member in [
        "connectionObtainTimer",
        "totalConnectionGauge",
        "recordConnectionAcquiredNanos",
        "trackBase",
        "close",
    ] {
        assert!(
            names.contains(&member),
            "{label}: expected member {member:?} in {names:?}"
        );
    }
    // `Object`'s members come from the JDK alone, so the run with it
    // proves the classpath reached the lookup.
    if jdk == Jdk::Present {
        assert!(
            names.contains(&"getClass"),
            "{label}: expected the JDK member `getClass` in {names:?}"
        );
    }
    for forbidden in [
        "IMetricsTracker",
        "PoolEntry",
        "Gauge",
        "Timer",
        "BaseTracker",
    ] {
        assert!(
            !names.contains(&forbidden),
            "{label}: unexpected type {forbidden:?} in {names:?}"
        );
    }
    assert!(
        found.items.iter().all(|i| !matches!(
            i.kind,
            CompletionKind::Class
                | CompletionKind::Interface
                | CompletionKind::Enum
                | CompletionKind::Keyword
        )),
        "{label}: unexpected non-member item in {:?}",
        found.items
    );
}
