// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gold fixture selection and instrumented runner orchestration.

use std::collections::BTreeSet;
use std::process::Command;

use anyhow::{Context, Result, ensure};
use vlie_xtask_core::filesystem::effects::FileSystem;
use vlie_xtask_verify::verify::TESTSUITE;
use vlie_xtask_verify::verify::coverage_plan::{Job, Suite, Work};
use vlie_xtask_verify::verify::graph::WorkspaceGraph;

use super::{
    MeasureIo, Measurement, captured, clean, coverage_environment, crate_of, fixture_programs,
    report, succeed, test_program_environment, write_part,
};
use crate::ci::coverage::model::{Measured, Part};
use crate::ci::exact_build::Built;

/// Resolves the exact fixture share of a gold job, refusing invalid shards,
/// unknown/duplicate fixtures and a partial layer set that the harness cannot
/// execute independently.
///
/// # Errors
/// Returns an error for a malformed job or an empty fixture share.
pub fn gold_share(
    job: &Job,
    inventory: impl FnOnce(Suite, &str) -> Result<Vec<String>>,
) -> Result<Vec<String>> {
    let Work::Gold {
        suite,
        ref language,
        shard,
        shards,
    } = job.work
    else {
        anyhow::bail!("{} is no gold job", job.name);
    };
    ensure!(
        shards > 0 && (1..=shards).contains(&shard),
        "{} has an invalid shard",
        job.name
    );
    ensure!(
        suite.languages().contains(&language.as_str()),
        "{} has an unknown language",
        job.name
    );
    let all = inventory(suite, language)?;
    let known: BTreeSet<_> = all.iter().collect();
    ensure!(
        known.len() == all.len(),
        "{} has duplicate fixtures in the inventory",
        job.name
    );
    let share = if job.gold_fixtures.is_empty() {
        // Deal neighboring fixtures in turn so similarly expensive work is
        // divided evenly between jobs.
        all.iter()
            .skip(shard - 1)
            .step_by(shards)
            .cloned()
            .collect::<Vec<_>>()
    } else {
        let selected: BTreeSet<_> = job.gold_fixtures.iter().collect();
        ensure!(
            selected.len() == job.gold_fixtures.len() && selected.is_subset(&known),
            "{} has duplicate or unknown fixtures",
            job.name
        );
        // The plan owns the exact fixture order for this job.
        job.gold_fixtures.clone()
    };
    ensure!(!share.is_empty(), "{} has no fixture", job.name);
    if suite == Suite::Layers {
        ensure!(
            shards == 1 && share.len() == all.len(),
            "{} must run the full layer language",
            job.name
        );
    }
    Ok(share)
}

impl Measurement<'_> {
    /// Measures the selected gold fixtures and writes a validated part.
    ///
    /// # Errors
    /// Returns an error when building, running, exporting or publishing fails.
    pub fn gold(&self, io: &mut impl MeasureIo, share: &[String]) -> Result<()> {
        let Self {
            root,
            plan,
            job,
            counted,
            out,
            verdict,
            scratch,
        } = *self;
        let Work::Gold {
            suite,
            ref language,
            ..
        } = job.work
        else {
            anyhow::bail!("{} is no gold job", job.name);
        };
        let environment = coverage_environment(io, root)?;
        clean(io, root, &environment)?;
        let name = match suite {
            Suite::Layers => "layers",
            Suite::Commands => "commands",
            Suite::Diagnostics | Suite::Pipeline => "diagnostics",
        };
        let mut build = Command::new("cargo");
        build.current_dir(root).envs(&environment).args([
            "test",
            "--locked",
            "-p",
            TESTSUITE,
            "--test",
            name,
            "--no-run",
            "--message-format=json-render-diagnostics",
        ]);
        let built = Built::parse(&captured(
            io,
            build,
            "building this job's instrumented gold harness",
        )?)?;
        let runner = built
            .runners
            .get(name)
            .with_context(|| format!("missing gold runner {name}"))?
            .clone();
        let mut command = Command::new(&runner);
        command.current_dir(root).envs(&environment);
        let mut objects = vec![runner];
        if suite == Suite::Commands {
            let graph = WorkspaceGraph::load_with(root, io.files())?;
            let programs =
                fixture_programs(io, root, &graph, &["vlie-tests".to_owned()], &environment)?;
            test_program_environment(&mut command, &programs);
            objects.extend(programs.into_values());
        }
        if suite == Suite::Layers {
            for other in ["java", "kotlin"].iter().filter(|other| *other != language) {
                command.args(["--skip", &format!("/{other}/")]);
            }
        } else {
            let list = scratch.join("fixtures.txt");
            io.files()
                .write(&list, (share.join("\n") + "\n").as_bytes())
                .context("writing the fixtures")?;
            command.env("VLIE_GOLD_ONLY", &list);
        }
        if !job.edits.is_empty() {
            command.env("VLIE_GOLD_EDITS", &job.edits);
        }
        succeed(io, command, "running this job’s instrumented gold harness")?;
        if let Some(path) = verdict {
            io.files().write(path, b"passed\n")?;
        }
        let (mut files, damaged_profiles) =
            report(io, root, counted, scratch, &objects, &environment)?;
        files.retain(|path, _| {
            crate_of(plan, path)
                .and_then(|krate| plan.crates.get(krate))
                .is_some_and(|info| !info.test_crate)
        });
        let part = Part {
            commit: plan.commit.clone(),
            tree: plan.tree.clone(),
            job: job.name.clone(),
            measured: Measured::Gold {
                fixtures: share.len() as u64,
            },
            test_ids: None,
            damaged_profiles,
            files,
        };
        crate::ci::coverage::combine::check_part(plan, &part, counted)?;
        write_part(io.files(), out, &job.name, &part)
    }
}
