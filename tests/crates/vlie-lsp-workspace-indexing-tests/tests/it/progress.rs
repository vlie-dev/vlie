// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the client is told while its folders are read (REQ-8808).

use std::ops::ControlFlow;
use std::path::PathBuf;
use std::time::Instant;

use serde_json::json;
use tokio::sync::mpsc::unbounded_channel;
use vlie_lsp_delivery::window::{Progress, ProgressReady, Window, start_progress};
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::window_log::log_info;
use vlie_lsp_workspace_indexing::{report_step, scan_sources};
use vlie_test_mocks::lsp::Wire;
use vlie_vfs::Vfs;

use crate::support::{Daemon, Disk, done};

/// The line of the log that follows all a test reports.
const FENCE: &str = "all is reported";

/// A progress a client shows.
struct Shown {
    client: Client,
    wire: Wire,
    progress: Progress,
}

impl Shown {
    async fn start() -> Self {
        let (sender, mut ready) = unbounded_channel();
        let mut router = async_lsp::router::Router::new(());
        router.event::<ProgressReady<()>>(move |(), started| {
            let _ = sender.send(started.progress);
            ControlFlow::Continue(())
        });
        let (client, mut wire) = Wire::capture_with(router);
        client
            .filter()
            .set_client(json!({"window": {"workDoneProgress": true}}));
        let mut window = Window::default();
        window.configure(None, false, true);
        start_progress(&mut window, &client, "Indexing", ());
        // It answers the request that creates the token.
        wire.until(|message| message["params"]["value"]["kind"] == "begin")
            .await;
        let progress = ready.recv().await.unwrap();
        Shown {
            client,
            wire,
            progress,
        }
    }

    /// The reports the client got, each its text and percentage.
    async fn reports(&mut self) -> Vec<(String, u64)> {
        log_info(&self.client, FENCE);
        let mut reports = Vec::new();
        loop {
            let message = self.wire.next().await;
            if message["params"]["message"] == FENCE {
                return reports;
            }
            let value = &message["params"]["value"];
            assert_eq!(value["kind"], "report", "{message}");
            let text = value["message"].as_str().unwrap().to_owned();
            reports.push((text, value["percentage"].as_u64().unwrap()));
        }
    }

    /// The reports of reading `roots`.
    async fn scanning(
        &mut self,
        disk: &Disk,
        roots: &[PathBuf],
        daemon: Option<&Daemon>,
    ) -> Vec<(String, u64)> {
        done(scan_sources(
            roots.to_vec(),
            &Vfs::new().disk_reader(),
            &disk.cache(),
            daemon.map(|daemon| &daemon.sharing),
            self.progress.clone(),
            Instant::now(),
        ));
        self.reports().await
    }
}

fn expected(reports: &[(&str, u64)]) -> Vec<(String, u64)> {
    reports
        .iter()
        .map(|&(text, percentage)| (text.to_owned(), percentage))
        .collect()
}

/// The count starts at none, follows each file, and ends with the step that
/// comes after the files.
#[tokio::test]
async fn each_file_of_a_small_folder_is_counted() {
    let disk = Disk::of(&[
        ("app/A.java", "class A {}"),
        ("app/B.java", "class B {}"),
        ("app/C.kt", "class C"),
    ]);
    let mut shown = Shown::start().await;
    assert_eq!(
        shown.scanning(&disk, &[disk.folder("app")], None).await,
        expected(&[
            ("Indexing: 0/3 files", 0),
            ("Indexing: 1/3 files", 33),
            ("Indexing: 2/3 files", 66),
            ("Indexing: 3/3 files", 100),
            ("Indexing: 3/3 files, reading the index store", 100),
        ])
    );
}

/// A report is sent when the percentage moves, so their number is bounded
/// by the percentages and not by the files.
#[tokio::test]
async fn a_large_folder_sends_one_report_for_each_percentage() {
    let disk = Disk::new();
    for index in 0..250 {
        disk.write(
            &format!("app/C{index}.java"),
            &format!("class C{index} {{}}"),
        );
    }
    let mut shown = Shown::start().await;
    let reports = shown.scanning(&disk, &[disk.folder("app")], None).await;
    let percentages: Vec<_> = reports.iter().map(|report| report.1).collect();
    let each: Vec<u64> = (0..=100).chain([100]).collect();
    assert_eq!(percentages, each);
    // 1% of 250 files is reached by the third.
    assert_eq!(reports[1].0, "Indexing: 3/250 files");
}

/// Folders that share nothing are counted as one, since all their files are
/// known before the first is read.
#[tokio::test]
async fn several_folders_are_counted_together() {
    let disk = Disk::of(&[("one/A.java", "class A {}"), ("two/B.kt", "class B")]);
    let mut shown = Shown::start().await;
    let roots = [disk.folder("one"), disk.folder("two")];
    assert_eq!(
        shown.scanning(&disk, &roots, None).await,
        expected(&[
            ("Indexing: 0/2 files", 0),
            ("Indexing: 1/2 files", 50),
            ("Indexing: 2/2 files", 100),
            ("Indexing: 2/2 files, reading the index store", 100),
        ])
    );
}

/// A session of a daemon learns the files of a folder when it comes to it,
/// so each report names the folder, and the percentage never goes back.
#[tokio::test]
async fn shared_folders_are_counted_one_by_one() {
    let disk = Disk::of(&[
        ("one/A.java", "class A {}"),
        ("two/B.kt", "class B"),
        ("two/C.kt", "class C"),
    ]);
    std::fs::create_dir(disk.folder("none")).unwrap();
    let mut shown = Shown::start().await;
    let roots = ["one", "none", "two"].map(|name| disk.folder(name));
    assert_eq!(
        shown.scanning(&disk, &roots, Some(&Daemon::new())).await,
        expected(&[
            ("Indexing: 0/1 files (folder 1/3)", 0),
            ("Indexing: 1/1 files (folder 1/3)", 33),
            ("Indexing: 0/0 files (folder 2/3)", 66),
            ("Indexing: 0/2 files (folder 3/3)", 66),
            ("Indexing: 1/2 files (folder 3/3)", 83),
            ("Indexing: 2/2 files (folder 3/3)", 100),
            ("Indexing: 3/3 files, reading the index store", 100),
        ])
    );
}

/// One folder needs no number, whoever reads it.
#[tokio::test]
async fn a_single_shared_folder_is_not_numbered() {
    let disk = Disk::of(&[("app/A.java", "class A {}")]);
    let mut shown = Shown::start().await;
    let daemon = Daemon::new();
    assert_eq!(
        shown
            .scanning(&disk, &[disk.folder("app")], Some(&daemon))
            .await,
        expected(&[
            ("Indexing: 0/1 files", 0),
            ("Indexing: 1/1 files", 100),
            ("Indexing: 1/1 files, reading the index store", 100),
        ])
    );
}

/// A folder without a source is done as soon as it was walked.
#[tokio::test]
async fn an_empty_folder_is_complete_at_once() {
    let disk = Disk::new();
    std::fs::create_dir(disk.folder("app")).unwrap();
    let mut shown = Shown::start().await;
    assert_eq!(
        shown.scanning(&disk, &[disk.folder("app")], None).await,
        expected(&[
            ("Indexing: 0/0 files", 100),
            ("Indexing: 0/0 files, reading the index store", 100),
        ])
    );
}

/// Each later step keeps the count of the files and says what it does.
#[tokio::test]
async fn a_later_step_reports_every_file_as_read() {
    let mut shown = Shown::start().await;
    report_step(&shown.progress, 12, "loading the classpath");
    assert_eq!(
        shown.reports().await,
        expected(&[("Indexing: 12/12 files, loading the classpath", 100)])
    );
}
