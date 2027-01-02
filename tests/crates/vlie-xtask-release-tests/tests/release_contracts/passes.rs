// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use serde_json::Value;
use vlie_xtask_core::workspace::workspace_root;
use vlie_xtask_release::release::passes::*;

const COMBINATIONS: [Passes; 4] = [
    Passes {
        pgo: false,
        bolt: false,
    },
    Passes {
        pgo: false,
        bolt: true,
    },
    Passes {
        pgo: true,
        bolt: false,
    },
    Passes {
        pgo: true,
        bolt: true,
    },
];

/// The platforms whose engine BOLT can rewrite.
const ELF: [&str; 3] = ["linux-x64-glibc", "linux-arm64-glibc", "linux-arm64-musl"];

fn workflow(name: &str) -> Value {
    let path = workspace_root()
        .unwrap()
        .join(format!(".github/workflows/{name}.yml"));
    oneyaml::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// The steps of the native build, and the rows of its matrix.
fn build() -> (Vec<Value>, Vec<Value>) {
    let job = &workflow("release-build")["jobs"]["build"];
    let list = |value: &Value| value.as_array().unwrap().clone();
    (
        list(&job["steps"]),
        list(&job["strategy"]["matrix"]["include"]),
    )
}

#[test]
fn a_run_that_publishes_has_no_pass() {
    for asked in COMBINATIONS {
        assert_eq!(asked.of_run(true), Passes::default());
        assert_eq!(asked.of_run(false), asked);
    }
    assert_eq!(
        COMBINATIONS.map(|passes| passes.to_string()),
        ["", "BOLT", "PGO", "PGO and BOLT"]
    );
}

/// Both switches are off unless a caller sets them, and `release.yml` sets them
/// to what `release:check-tag` allows.
#[test]
fn only_a_run_by_hand_turns_a_pass_on() {
    let build = workflow("release-build");
    let release = workflow("release");
    for pass in ["pgo", "bolt"] {
        let input = &build["on"]["workflow_call"]["inputs"][pass];
        assert_eq!(input["type"], "boolean");
        assert_eq!(input["default"], false);
        let input = &release["on"]["workflow_dispatch"]["inputs"][pass];
        assert_eq!(input["type"], "boolean");
        assert_eq!(input["default"], false);
        assert_eq!(
            release["jobs"]["build"]["with"][pass],
            format!("${{{{ needs.meta.outputs.{pass} == 'true' }}}}")
        );
        assert_eq!(
            release["jobs"]["meta"]["outputs"][pass],
            format!("${{{{ steps.version.outputs.{pass} }}}}")
        );
    }
    let steps = release["jobs"]["meta"]["steps"].as_array().unwrap();
    let step = |task: &str| steps.iter().find(|step| step["run"] == task).unwrap();
    let check = step("mise run release:check-tag");
    assert_eq!(check["id"], "version");
    assert_eq!(check["env"]["PGO"], "${{ inputs.pgo }}");
    assert_eq!(check["env"]["BOLT"], "${{ inputs.bolt }}");
    assert!(check["env"].get("MEASURE").is_none());
    assert!(
        release["on"]["workflow_dispatch"]["inputs"]
            .get("measure")
            .is_none()
    );
    // The tools are those of the passes that the run gets.
    let tools = step("mise run release:check-tools");
    assert_eq!(tools["env"]["PGO"], "${{ steps.version.outputs.pgo }}");
    assert_eq!(tools["env"]["BOLT"], "${{ steps.version.outputs.bolt }}");
    let prepare = workflow("release-prepare").to_string();
    assert!(prepare.contains("mise run release:check-tools\""));
    assert!(!prepare.contains("inputs.pgo") && !prepare.contains("\"PGO\""));
}

#[test]
fn each_pass_runs_its_own_steps_and_both_share_the_preparation() {
    let (steps, rows) = build();
    assert_eq!(rows.len(), 8);
    let shared = [
        "Install Maven, Gradle, and the JDKs of the training projects",
        "Build the corpus tool",
        "Prepare the training projects",
    ];
    let pgo = [
        "Install the profile tools",
        "Build the instrumented engine",
        "Collect and merge the profile",
    ];
    let bolt = ["Install BOLT", "Lay out the engine with BOLT"];
    // What no build without a pass may start.
    let training = [
        "pgo:",
        "llvm-tools",
        "-p vlie-source-conformance-corpus",
        "profile-generate",
        "install-bolt",
        "java maven gradle",
    ];
    for passes in COMBINATIONS {
        for row in &rows {
            let platform = row["platform"].as_str().unwrap();
            let elf = ELF.contains(&platform);
            assert_eq!(row["bolt"] == true, elf, "{platform}");
            let place = format!("{platform} with {passes:?}");
            let runs: Vec<_> = steps
                .iter()
                .filter(|step| {
                    // `measure` needs a pass, which `of_run` checks.
                    let condition = step["if"].as_str().unwrap_or("");
                    !condition.contains("inputs.measure") && passes.allow(condition, row)
                })
                .collect();
            let has = |name: &str| runs.iter().any(|step| step["name"] == name);
            let lays_out = passes.bolt && elf;
            for name in shared {
                assert_eq!(has(name), passes.pgo || lays_out, "{name}: {place}");
            }
            for name in pgo {
                assert_eq!(has(name), passes.pgo, "{name}: {place}");
            }
            for name in bolt {
                assert_eq!(has(name), lays_out, "{name}: {place}");
            }
            if !passes.pgo && !lays_out {
                for step in &runs {
                    for needle in training {
                        assert!(!step.to_string().contains(needle), "{step}: {place}");
                    }
                }
            }
            for name in [
                "Build xtask",
                "Build the client and engine",
                "Check the version and build identity",
                "Keep the binaries",
            ] {
                assert!(has(name), "{name}: {place}");
            }
        }
    }
    // The shorter limit is for a build without either.
    assert_eq!(
        workflow("release-build")["jobs"]["build"]["timeout-minutes"],
        "${{ (inputs.pgo || inputs.bolt) && 330 || 120 }}"
    );
}

/// Runs the build step with a stand-in for Cargo that writes down its flags.
#[cfg(unix)]
#[test]
fn the_engine_gets_only_the_flags_of_its_passes() {
    use std::process::Command;

    let (steps, _) = build();
    let step = steps
        .iter()
        .find(|step| step["name"] == "Build the client and engine")
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    vlie_test_support::write_executable(
        dir.path().join("cargo"),
        "#!/bin/sh\necho \"$* [${RUSTFLAGS-unset}]\" >> \"$LOG\"\n",
    )
    .unwrap();
    let path = std::env::var("PATH").unwrap();
    let profile = " -C profile-use=/p.profdata";
    let relocations = " -C link-arg=-Wl,--emit-relocs";
    for passes in COMBINATIONS {
        for given in [None, Some("-C target-feature=+crt-static")] {
            fs::write(&log, "").unwrap();
            let mut command = Command::new("bash");
            command
                .args(["-c", step["run"].as_str().unwrap()])
                .env("PATH", format!("{}:{path}", dir.path().display()))
                .env("LOG", &log)
                .env("TARGET", "t")
                .env("PROFILE", "/p.profdata")
                .env("PGO", passes.pgo.to_string())
                .env("BOLT", passes.bolt.to_string())
                .env_remove("RUSTFLAGS");
            if let Some(given) = given {
                command.env("RUSTFLAGS", given);
            }
            assert!(command.status().unwrap().success());
            let mut flags = given.unwrap_or_default().to_owned();
            if passes.pgo {
                flags.push_str(profile);
            }
            if passes.bolt {
                flags.push_str(relocations);
            }
            // Cargo ignores its configuration when RUSTFLAGS is set at all.
            if flags.is_empty() {
                "unset".clone_into(&mut flags);
            }
            let build = "build --locked --profile dist -p";
            assert_eq!(
                fs::read_to_string(&log).unwrap(),
                format!(
                    "{build} vlie --target t [{}]\n{build} vlied --target t [{flags}]\n",
                    given.unwrap_or("unset")
                )
            );
        }
    }
}

#[test]
fn the_switches_and_elf_row_control_the_workflow_expression() {
    use serde_json::json;

    for passes in COMBINATIONS {
        for supported in [false, true] {
            let row = json!({"bolt": supported});
            assert_eq!(passes.allow("inputs.pgo", &row), passes.pgo);
            assert_eq!(
                passes.allow(" inputs.bolt && matrix.bolt ", &row),
                passes.bolt && supported
            );
            assert_eq!(
                passes.allow("inputs.pgo || inputs.bolt && matrix.bolt", &row),
                passes.pgo || passes.bolt && supported
            );
            assert!(passes.allow("success()", &row));
            assert_eq!(passes.any(), passes.bolt || passes.pgo);
        }
    }
}
