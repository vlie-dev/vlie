// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the workflows of the editors and the user guide keep: pinned editors in
//! the blocking gate, one writer for each cache, and no build that no job runs.

use std::collections::BTreeMap;

use anyhow::{Context as _, Result};
use serde_json::Value;

use crate::support::{repo_root, workflow};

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
    let asked = &gate["jobs"]["editors"]["with"]["neovim-nightly"];
    assert!(asked.is_null() || *asked == false, "ci.yml asks for {asked}");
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
                used.entry(editor).or_default().push(format!("{name}/{job}"));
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
        ("emacs", "editor-emacs/checks guide/guide"),
        ("helix", "guide/guide"),
        (
            "neovim",
            "editor-neovim/checks editor-neovim/end-to-end guide/guide",
        ),
        ("vim", "editor-vim/plugins guide/guide"),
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
    for editor in ["emacs", "helix", "neovim", "vim"] {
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
    let mut serverful = Vec::new();
    for editor in EDITORS {
        let workflow = load(&format!("editor-{editor}"))?;
        let downloads = steps(&workflow)
            .into_iter()
            .any(|(_, step)| text(step, "uses").starts_with("actions/download-artifact@"));
        let needs = &editors["jobs"][*editor]["needs"];
        assert_eq!(*needs == "binaries", downloads, "{editor} needs {needs}");
        if downloads {
            serverful.push(format!("\"{editor}\""));
        }
    }
    let condition = text(&editors["jobs"]["binaries"], "if");
    let expected = format!(
        "contains(fromJSON('[\"all\",{}]'), inputs.editors)",
        serverful.join(",")
    );
    assert!(condition.contains(&expected), "{condition}");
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
