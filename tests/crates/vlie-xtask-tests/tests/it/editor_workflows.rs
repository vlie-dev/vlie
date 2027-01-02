// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the workflows of the editors and the user guide keep: pinned editors in
//! the blocking gate, one writer for each cache, and no build that no job runs.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use anyhow::{Context as _, Result};
use serde_json::Value;
use vlie_test_support::{copy_executable, write_executable};

use crate::support::{prepend_path, repo_root, workflow};

const EDITORS: &[&str] = &[
    "vscode", "neovim", "vim", "emacs", "helix", "sublime", "zed",
];

fn load(name: &str) -> Result<Value> {
    oneyaml::from_str(&workflow(name)?).with_context(|| format!("{name}.yml"))
}

/// The workflows of the editors, and that of the guide.
fn workflows() -> Result<Vec<(String, Value)>> {
    EDITORS
        .iter()
        .map(|editor| format!("editor-{editor}"))
        .chain(["guide".to_owned(), "grammars".to_owned()])
        .map(|name| Ok((name.clone(), load(&name)?)))
        .collect()
}

/// Every step of a workflow, with the name of its job.
fn steps(workflow: &Value) -> Vec<(&str, &Value)> {
    let jobs = workflow["jobs"].as_object().into_iter().flatten();
    jobs.flat_map(|(job, value)| {
        let steps = value["steps"].as_array().into_iter().flatten();
        steps.map(move |step| (job.as_str(), step))
    })
    .collect()
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn sets_up_editor(step: &Value) -> bool {
    text(step, "uses") == "./.github/actions/setup-editor"
}

/// The gate's result depends on the change alone, so only the nightly run asks
/// for a build of Neovim that changes on its own.
#[test]
fn only_an_input_adds_the_nightly_neovim() -> Result<()> {
    let neovim = load("editor-neovim")?;
    assert_eq!(
        neovim["jobs"]["checks"]["strategy"]["matrix"]["neovim"],
        r#"${{ fromJSON(inputs.nightly && '["oldest","stable","nightly"]' || '["oldest","stable"]') }}"#
    );
    assert_eq!(
        neovim["on"]["workflow_call"]["inputs"]["nightly"]["default"],
        false
    );

    let editors = load("editors")?;
    for trigger in ["workflow_call", "workflow_dispatch"] {
        let input = &editors["on"][trigger]["inputs"]["neovim-nightly"];
        assert_eq!(input["default"], false, "{trigger}");
    }
    assert_eq!(
        editors["jobs"]["neovim"]["with"]["nightly"],
        "${{ inputs.neovim-nightly }}"
    );
    let gate = load("ci")?;
    let asked = &gate["jobs"]["server-editors"]["with"]["neovim-nightly"];
    assert!(
        asked.is_null() || *asked == false,
        "ci.yml asks for {asked}"
    );
    Ok(())
}

/// `setup-editor` takes the first release for `oldest` and the second one for
/// `stable`.
#[test]
fn neovim_pins_its_oldest_release_before_the_stable_one() -> Result<()> {
    let manifest = std::fs::read_to_string(repo_root()?.join("editors/neovim/mise.toml"))?;
    let manifest: toml::Table = toml::from_str(&manifest)?;
    let releases = manifest["tools"]["neovim"]
        .as_array()
        .context("the releases of Neovim")?
        .iter()
        .map(|release| {
            let release = release.as_str().context("a release")?;
            let numbers = release.split('.').map(str::parse::<u32>);
            Ok(numbers.collect::<Result<Vec<_>, _>>()?)
        })
        .collect::<Result<Vec<_>>>()?;
    assert_eq!(releases.len(), 2, "{releases:?}");
    assert!(releases[0] < releases[1], "{releases:?}");
    assert!(releases.iter().all(|release| release.len() == 3));
    Ok(())
}

#[test]
fn every_job_that_runs_an_editor_takes_the_pinned_one() -> Result<()> {
    let mut used: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, value) in workflows()? {
        for (job, step) in steps(&value) {
            if sets_up_editor(step) {
                let editor = text(&step["with"], "editor").to_owned();
                used.entry(editor)
                    .or_default()
                    .push(format!("{name}/{job}"));
            }
            let run = text(step, "run");
            assert!(
                !run.contains("apt-get") && !run.contains("releases/download"),
                "{name}/{job} installs a program by itself: {run}"
            );
        }
    }
    let used: Vec<_> = used
        .iter()
        .map(|(editor, jobs)| (editor.as_str(), jobs.join(" ")))
        .collect();
    let expected = [
        ("emacs", "editor-emacs/checks"),
        ("neovim", "editor-neovim/checks editor-neovim/end-to-end"),
        ("vim", "editor-vim/plugins"),
    ];
    let expected = expected.map(|(editor, jobs)| (editor, jobs.to_owned()));
    assert_eq!(used, expected);
    Ok(())
}

/// Two jobs that save the same key at once waste the upload of one of them.
#[test]
fn one_job_saves_each_cache() -> Result<()> {
    let mut savers: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, value) in workflows()? {
        let steps = steps(&value);
        for (job, step) in &steps {
            let place = format!("{name}/{job}");
            if sets_up_editor(step) {
                let save = &step["with"]["save"];
                let editor = text(&step["with"], "editor");
                if save.is_null() || *save == false {
                    continue;
                }
                // A matrix names the one leg that saves.
                let one = *save == true || *save == "${{ matrix.neovim == 'oldest' }}";
                assert!(one, "{place} saves {editor} when {save}");
                savers.entry(editor.to_owned()).or_default().push(place);
            } else if text(step, "uses").starts_with("actions/cache/save@") {
                let restored = text(&step["with"], "key")
                    .strip_prefix("${{ steps.")
                    .and_then(|key| key.strip_suffix(".outputs.cache-primary-key }}"))
                    .with_context(|| format!("{place} saves a key it did not restore"))?;
                let (_, restore) = steps
                    .iter()
                    .find(|(owner, step)| owner == job && text(step, "id") == restored)
                    .with_context(|| format!("{place} has no step {restored}"))?;
                let key = text(&restore["with"], "key").to_owned();
                savers.entry(key).or_default().push(place);
            }
        }
    }
    for editor in ["emacs", "neovim", "vim"] {
        assert!(savers.contains_key(editor), "nothing saves {editor}");
    }
    for (key, jobs) in &savers {
        assert_eq!(jobs.len(), 1, "{key} is saved by {jobs:?}");
    }
    // Of the jobs of a matrix, one saves.
    let grammars = load("grammars")?;
    let save = steps(&grammars)
        .into_iter()
        .find(|(_, step)| text(step, "uses").starts_with("actions/cache/save@"))
        .context("the npm cache of the grammars")?;
    assert!(text(save.1, "if").contains("matrix.task == 'check:textmate'"));
    Ok(())
}

/// A run by hand builds the binaries only for the editors whose jobs download
/// them, and only those wait for the build.
#[test]
fn editors_without_a_server_need_no_build() -> Result<()> {
    let editors = load("editors")?;
    let (mut serverful, mut debug, mut release) = (Vec::new(), Vec::new(), Vec::new());
    for editor in EDITORS {
        let workflow = load(&format!("editor-{editor}"))?;
        let downloads: Vec<_> = steps(&workflow)
            .into_iter()
            .filter(|(_, step)| text(step, "uses").starts_with("actions/download-artifact@"))
            .map(|(_, step)| text(&step["with"], "name"))
            .collect();
        let needs = &editors["jobs"][*editor]["needs"];
        assert_eq!(
            *needs == "binaries",
            !downloads.is_empty(),
            "{editor} needs {needs}"
        );
        if !downloads.is_empty() {
            serverful.push(*editor);
        }
        if downloads.contains(&"debug-binaries") {
            debug.push(*editor);
        }
        if downloads
            .iter()
            .any(|name| name.contains("release-binaries"))
        {
            release.push(*editor);
        }
    }
    // An input can name several editors, so each is looked up as a word.
    let one_of = |editors: &[&str]| {
        let words = editors
            .iter()
            .map(|editor| format!(" || contains(format(' {{0}} ', inputs.editors), ' {editor} ')"));
        format!("inputs.editors == 'all'{}", words.collect::<String>())
    };
    let binaries = &editors["jobs"]["binaries"];
    assert_eq!(
        text(binaries, "if"),
        format!("inputs.standalone && ({})", one_of(&serverful))
    );
    assert_eq!(
        text(&binaries["with"], "debug"),
        format!("${{{{ inputs.systems == 'Linux' || {} }}}}", one_of(&debug))
    );
    assert_eq!(
        text(&binaries["with"], "release"),
        format!(
            "${{{{ inputs.systems != 'Linux' && ({}) && inputs.systems || '' }}}}",
            one_of(&release)
        )
    );
    Ok(())
}

/// The end-to-end jobs depend on the preparation, and a change to an editor
/// alone runs no other test of `xtask`.
#[test]
fn the_vscode_tasks_test_the_preparation_of_the_end_to_end_project() -> Result<()> {
    let root = repo_root()?;
    let tests = fs::read_to_string(
        root.join("tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs"),
    )?;
    let e2e = tests
        .split_once("mod e2e {")
        .context("the e2e test module")?
        .1;
    assert!(
        e2e.split_once("mod gradle {")
            .context("the next module")?
            .0
            .contains("#[test]"),
        "the filter finds no test"
    );
    let manifest = fs::read_to_string(root.join("editors/vscode/mise.toml"))?;
    let manifest: toml::Table = toml::from_str(&manifest)?;
    for task in ["test:unit", "test"] {
        let run = manifest["tasks"][task]["run"]
            .as_array()
            .context("the commands")?;
        let command =
            "cargo test --locked -p vlie-xtask-test-stores-tests --test test_stores_api e2e::";
        assert!(
            run.iter().any(|run| run.as_str() == Some(command)),
            "{task}: {run:?}"
        );
    }
    let checks = load("editor-vscode")?;
    let runs = |(job, step): &(&str, &Value)| {
        *job == "checks" && text(step, "run") == "mise run //vscode:test"
    };
    assert!(steps(&checks).iter().any(runs));
    Ok(())
}

/// The steps of the action `setup-editor`.
fn setup_editor() -> Result<Vec<Value>> {
    let action = fs::read_to_string(repo_root()?.join(".github/actions/setup-editor/action.yml"))?;
    let action: Value = oneyaml::from_str(&action)?;
    Ok(action["runs"]["steps"]
        .as_array()
        .context("the steps")?
        .clone())
}

/// Runs the script of a step of an action, and returns what it wrote to the
/// file that `written` names.
fn run_step(
    step: &Value,
    bin: &Path,
    written: &str,
    env: &[(&str, &str)],
) -> Result<(Output, String)> {
    let file = bin.join("written");
    fs::write(&file, "")?;
    let output = Command::new("bash")
        .args([
            "--noprofile",
            "--norc",
            "-e",
            "-o",
            "pipefail",
            "-c",
            text(step, "run"),
        ])
        .current_dir(repo_root()?)
        .env("PATH", prepend_path(bin)?)
        .env(written, &file)
        .envs(env.iter().copied())
        .output()?;
    Ok((output, fs::read_to_string(file)?))
}

/// The nightly build and a release touch no cache, and the nightly build comes
/// without the pinned ones.
#[test]
fn an_editor_is_cached_only_at_its_pins_and_when_asked() -> Result<()> {
    let steps = setup_editor()?;
    let pin = steps
        .iter()
        .find(|step| step["id"] == "pin")
        .context("the pins")?;
    let directory = tempfile::tempdir()?;
    for (editor, release, cache, system, installed, cached) in [
        ("neovim", "oldest", "true", "Linux", "neovim", "true"),
        ("neovim", "stable", "true", "Linux", "neovim", "true"),
        (
            "neovim",
            "nightly",
            "true",
            "Linux",
            "neovim@nightly",
            "false",
        ),
        ("neovim", "oldest", "true", "Windows", "neovim", "false"),
        ("vim", "oldest", "false", "Linux", "conda:vim", "false"),
    ] {
        let env = [
            ("EDITOR_NAME", editor),
            ("RELEASE", release),
            ("CACHE", cache),
            ("RUNNER_OS", system),
        ];
        let (output, written) = run_step(pin, directory.path(), "GITHUB_OUTPUT", &env)?;
        assert!(output.status.success(), "{editor} {release}");
        for line in [format!("install={installed}"), format!("cached={cached}")] {
            assert!(
                written.lines().any(|found| found == line),
                "no {line} in {written}"
            );
        }
    }

    let caches: Vec<_> = steps
        .iter()
        .filter(|step| text(step, "uses").starts_with("actions/cache"))
        .collect();
    assert_eq!(caches.len(), 2);
    for step in caches {
        let condition = text(step, "if");
        let first = condition.split(" && ").next().unwrap_or_default();
        assert_eq!(first, "steps.pin.outputs.cached == 'true'");
        assert!(!condition.contains("||"), "{condition}");
    }
    let installs: Vec<_> = steps
        .iter()
        .filter(|step| text(step, "uses") == "./.github/actions/setup-mise")
        .map(|step| &step["with"]["tools"])
        .collect();
    assert_eq!(installs, ["${{ steps.pin.outputs.install }}"]);
    Ok(())
}

/// Where an editor keeps its programs is for mise to say. `mise exec` drops that
/// directory from the `PATH`, so the job's own configuration has to name the
/// editor too.
#[test]
fn an_editor_comes_from_the_directory_that_mise_names() -> Result<()> {
    let steps = setup_editor()?;
    let path = steps.last().context("a step")?;
    let directory = tempfile::tempdir()?;
    let bin = directory.path();
    for release in ["0.1", "0.2", "nightly"] {
        fs::create_dir_all(bin.join(release).join("programs"))?;
    }
    write_executable(
        bin.join("mise"),
        r#"#!/bin/sh
root=${0%/*}
case "$*" in
    "-C editors/neovim current neovim") echo "0.1 0.2" ;;
    "-C editors/neovim bin-paths neovim@"*) echo "$root/${4#*@}/programs" ;;
    "config set --global --type string tools.neovim "*) echo "$7" > "$root/used" ;;
    *) exit 1 ;;
esac
"#,
    )?;
    let run = |release: &str| {
        let env = [
            ("DIRECTORY", "editors/neovim"),
            ("TOOL", "neovim"),
            ("RELEASE", release),
        ];
        run_step(path, bin, "GITHUB_PATH", &env)
    };
    for (release, expected) in [("oldest", "0.1"), ("stable", "0.2"), ("nightly", "nightly")] {
        let (output, written) = run(release)?;
        assert!(output.status.success(), "{release}");
        let used = fs::read_to_string(bin.join("used"))?;
        assert_eq!(used.trim_end(), expected, "{release}");
        let expected = bin.join(expected).join("programs");
        assert_eq!(Path::new(written.trim_end()), expected, "{release}");
    }
    // mise prints nothing for a release that isn't pinned or installed.
    write_executable(bin.join("mise"), "#!/bin/sh\n")?;
    for release in ["stable", "nightly"] {
        let (output, written) = run(release)?;
        assert!(!output.status.success(), "{release}");
        assert_eq!(written, "", "{release}");
    }
    Ok(())
}

/// Each mode of ALE has to write its own result.
#[test]
fn a_silent_vim_does_not_pass_with_the_last_result() -> Result<()> {
    let root = repo_root()?;
    let directory = tempfile::tempdir()?;
    let copy = directory.path();
    let test = copy.join("editors/vim/test");
    fs::create_dir_all(test.join("fixtures/my project"))?;
    copy_executable(root.join("editors/vim/test/run.sh"), test.join("run.sh"))?;
    write_executable(test.join("coc.sh"), "#!/bin/sh\necho coc ran\n")?;
    let bin = copy.join("bin");
    fs::create_dir(&bin)?;
    // Both plugins are at the commits that the script pins.
    write_executable(
        bin.join("git"),
        r#"#!/bin/sh
case "$1" in
    *ale-4.0.0/.git) echo 1c91102112ac5addbdbf178268c61a2ead64fb2a ;;
    *coc-0.0.82/.git) echo 1d3c525e2d6af0c07ed19fa7a5016ffc6a9e8421 ;;
    *) exit 1 ;;
esac
"#,
    )?;
    write_executable(
        bin.join("vim"),
        "#!/bin/sh\n[ \"$VLIE_ALE_MODE\" = \"$SILENT\" ] || echo \"ok $VLIE_ALE_MODE\" > \"$VLIE_VIM_RESULT\"\n",
    )?;
    for (silent, passes) in [("none", true), ("lsp", false), ("check", false)] {
        let output = Command::new(test.join("run.sh"))
            .args(["vlie", "coc.tgz"])
            .current_dir(copy)
            .env("PATH", prepend_path(&bin)?)
            .env_remove("VLIE_VIM_BIN")
            .env("SILENT", silent)
            .output()?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            output.status.success(),
            passes,
            "{silent}: {stdout}{stderr}"
        );
        assert_eq!(stdout.contains("coc ran"), passes, "{silent}: {stdout}");
        assert_eq!(
            stderr.contains("no result: vim exited"),
            !passes,
            "{stderr}"
        );
    }
    Ok(())
}

/// The job for Dependabot's updates has a write token, so it runs only what the
/// default branch holds, and only once for each update.
#[test]
fn an_update_is_prepared_once_from_the_default_branch() -> Result<()> {
    let workflow = load("dependabot")?;
    let job = &workflow["jobs"]["normalize"];
    let condition = text(job, "if");
    assert!(condition.contains("workflow_run.display_title != 'CI (text edit)'"));
    assert!(text(&load("ci")?, "run-name").contains("'CI (text edit)'"));

    let steps = steps(&workflow);
    let (_, checkout) = steps.first().context("the checkout")?;
    assert_eq!(checkout["with"]["ref"], "${{ github.sha }}");
    let with_token: Vec<_> = steps
        .iter()
        .filter(|(_, step)| step.to_string().contains("github.token"))
        .collect();
    assert_eq!(with_token.len(), 1, "one step gets the token");
    let last = steps.last().context("a step")?;
    assert_eq!(with_token[0].1, last.1);
    assert!(text(last.1, "run").contains("--normalize-dependabot"));
    Ok(())
}
