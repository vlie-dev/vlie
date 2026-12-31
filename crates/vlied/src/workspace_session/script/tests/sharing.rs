// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which commands share an editor's workspace, or a warm session, when they
//! name the folder or its configuration by other paths.

use super::*;
use crate::{CheckOutcome, CheckReporting, CheckRequest, CheckScope, Measure};

fn check(
    session: &mut WorkspaceSession,
    project_dir: &Path,
    config: Option<&Path>,
) -> CheckOutcome {
    let request = CheckRequest {
        project_dir,
        config_path: config,
        jobs_flag: Some(1),
        scope: CheckScope::WorkingSet,
        min_severity: None,
        reporting: CheckReporting {
            strict: false,
            measure: Measure::default(),
            format: vlie::cli::OutputFormat::Text,
        },
    };
    session.check(request, |_| {}).unwrap()
}

#[test]
fn command_configuration_reads_run_on_the_caller() {
    use crate::workspace_session::editor::take_command_config_reads;

    let (_dir, root, _) = folder();
    let editor = Editor::open(&[&root]);
    let mut session = WorkspaceSession::retained();
    session.set_editor(Some(Arc::clone(&editor.endpoint)));
    take_command_config_reads();

    check(&mut session, &root, None);
    assert!(!session.is_loaded());
    assert_eq!(take_command_config_reads(), 1);

    check(&mut session, &root, Some(&root.join(".vlie.toml")));
    assert!(!session.is_loaded());
    assert_eq!(take_command_config_reads(), 2);

    let query = session
        .query(&root, vlie::cli::QueryOperation::Symbols, None, None)
        .unwrap();
    assert!(query.warm);
    assert!(!session.is_loaded());
    assert_eq!(take_command_config_reads(), 1);
}

/// REQ-6222, REQ-8853: a query finds the configuration above the link an editor opened
/// its folder through, so it shares the editor's workspace, and the workspace
/// it loads where it can't share has that configuration too.
#[cfg(unix)]
#[test]
fn navigation_reads_the_configuration_above_a_linked_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let file = root.join("A.java");
    std::fs::write(&file, "class Saved {}").unwrap();
    let links = tempfile::tempdir().unwrap();
    let named = links.path().join("link");
    std::os::unix::fs::symlink(&root, &named).unwrap();
    let config = "[lint.groups]\nno-such-group = \"off\"\n";
    std::fs::write(links.path().join(".vlie.toml"), config).unwrap();
    let request = crate::navigation::Request {
        query: crate::navigation::Query::Navigate {
            operation: vlie::cli::NavigationOperation::Definition,
            target: "A.java::Saved".to_owned(),
        },
        limit: None,
    };
    let inspect = |editor: &Editor| {
        let mut session = WorkspaceSession::retained();
        session.set_editor(Some(Arc::clone(&editor.endpoint)));
        let mut warnings = Vec::new();
        let answer = session
            .inspect(&named, None, &request, &mut |warning| {
                warnings.push(warning.to_owned());
            })
            .unwrap();
        assert_eq!(answer.code, 0);
        assert_eq!(answer.rows.len(), 1);
        warnings
            .iter()
            .any(|warning| warning.contains("no-such-group"))
    };

    // The disk snapshot of a shared workspace puts the unsaved text aside.
    let mut editor = Editor::connect(&[&named]);
    editor.edit(&file, "class Unsaved {}");
    editor.has_applied(&root, &file, "class Unsaved {}");
    settle(&editor.endpoint, &root);
    let revision = editor.revision(&root);
    assert!(!inspect(&editor), "no workspace is loaded");
    assert!(
        editor.revision(&root) > revision,
        "the editor's workspace answers"
    );

    // An editor with another folder can't serve the query.
    let other = tempfile::tempdir().unwrap();
    let editor = Editor::connect(&[&named, other.path()]);
    settle(&editor.endpoint, &root);
    assert!(inspect(&editor), "the loaded workspace has the setting");
}

/// REQ-6222: an editor's workspace doesn't serve a check of the same folder
/// through a link that the configuration above both gives other settings.
#[cfg(unix)]
#[test]
fn a_check_through_a_link_with_settings_of_its_own_shares_no_editor() {
    let (_dir, root, _) = folder();
    std::fs::remove_file(root.join(".vlie.toml")).unwrap();
    let links = tempfile::tempdir().unwrap();
    let config = "[lint]\nexclude = [\"first/**\"]\n";
    std::fs::write(links.path().join(".vlie.toml"), config).unwrap();
    let (first, second) = (links.path().join("first"), links.path().join("second"));
    std::os::unix::fs::symlink(&root, &first).unwrap();
    std::os::unix::fs::symlink(&root, &second).unwrap();
    let editor = Editor::connect(&[&first]);
    settle(&editor.endpoint, &root);
    for (project_dir, shares) in [(&first, true), (&second, false)] {
        let mut session = WorkspaceSession::retained();
        session.set_editor(Some(Arc::clone(&editor.endpoint)));
        check(&mut session, project_dir, None);
        assert_eq!(!session.is_loaded(), shares, "{}", project_dir.display());
    }
}

/// REQ-6222: a `check` runs on the workspace of an editor that names the
/// folder by another path, also when `--config` gives the folder's own
/// configuration by a third spelling, and loads nothing beside it.
#[test]
fn a_check_shares_an_editor_that_names_its_folder_by_another_path() {
    let (dir, root, _) = folder();
    #[cfg(unix)]
    let (_links, named) = {
        let links = tempfile::tempdir().unwrap();
        let named = links.path().join("link");
        std::os::unix::fs::symlink(dir.path(), &named).unwrap();
        (links, named)
    };
    #[cfg(not(unix))]
    let named = dir.path().to_path_buf();
    assert_ne!(named, root);
    let editor = Editor::connect(&[&named]);
    settle(&editor.endpoint, &root);
    let mut session = WorkspaceSession::retained();
    session.set_editor(Some(Arc::clone(&editor.endpoint)));
    let mut loads = |config: Option<&Path>| {
        check(&mut session, &root, config);
        session.is_loaded()
    };
    assert!(!loads(None), "the editor's workspace serves the check");
    assert!(
        !loads(Some(&named.join(".vlie.toml"))),
        "the folder's own configuration is no other one"
    );

    // Another configuration takes a workspace of the command's own.
    let other = tempfile::tempdir().unwrap();
    let config = other.path().join(".vlie.toml");
    std::fs::copy(root.join(".vlie.toml"), &config).unwrap();
    assert!(loads(Some(&config)));
}

/// REQ-6222: a configuration above a linked folder is one configuration by
/// each of its paths. Its globs leave the same files out, an editor's
/// workspace serves the check, and a session without an editor stays warm.
#[cfg(unix)]
#[test]
fn a_configuration_above_a_link_is_one_by_any_of_its_names() {
    let dir = tempfile::tempdir().unwrap();
    let link = |to: &Path, at: &Path| std::os::unix::fs::symlink(to, at).unwrap();
    let (real, links) = (dir.path().join("real"), dir.path().join("links"));
    let alias = dir.path().join("alias");
    std::fs::create_dir_all(real.join("gen")).unwrap();
    std::fs::create_dir(&links).unwrap();
    link(&real, &links.join("project"));
    link(&links, &alias);
    let unused = "import java.util.List;\n";
    std::fs::write(real.join("A.java"), format!("{unused}class A {{}}\n")).unwrap();
    std::fs::write(real.join("gen/B.java"), format!("{unused}class B {{}}\n")).unwrap();
    let config = "[lint]\nexclude = [\"project/gen/**\"]\n";
    std::fs::write(links.join(".vlie.toml"), config).unwrap();

    let editor = Editor::connect(&[&alias.join("project")]);
    settle(&editor.endpoint, &real.canonicalize().unwrap());
    let mut attached = WorkspaceSession::retained();
    attached.set_editor(Some(Arc::clone(&editor.endpoint)));
    let mut alone = WorkspaceSession::retained();
    let configs = [&alias, &links].map(|folder| folder.join(".vlie.toml"));
    let mut warm = false;
    for folder in [&alias, &links] {
        for config in [None, Some(&configs[0]), Some(&configs[1])] {
            let (project, config) = (folder.join("project"), config.map(PathBuf::as_path));
            let names = format!("{} with {config:?}", project.display());
            // The project has no model, which a finding of its own says.
            let files = |outcome: &CheckOutcome| -> Vec<_> {
                let found = outcome.diagnostics.iter().map(|found| &found.path);
                let sources = found.filter(|path| path.extension().is_some_and(|it| it == "java"));
                sources
                    .map(|path| path.file_name().unwrap().to_owned())
                    .collect()
            };
            let shared = check(&mut attached, &project, config);
            assert!(!attached.is_loaded(), "the editor serves {names}");
            assert_eq!(files(&shared), ["A.java"], "{names}");
            let own = check(&mut alone, &project, config);
            assert_eq!(own.timings.warm, warm, "{names}");
            assert_eq!(files(&own), ["A.java"], "{names}");
            warm = true;
        }
    }
}
