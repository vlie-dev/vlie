// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Actual Cargo and LLVM coverage adapter behavior.

use super::*;

/// Exercise the real profile directory and LLVM export, including on an
/// already instrumented parent test job.
#[test]
fn measure_exports_covered_lines_from_a_real_crate() -> Result<()> {
    let checkout = tempfile::tempdir()?;
    let root = checkout.path().canonicalize()?;
    let scratch = tempfile::tempdir()?;
    for (path, text) in [
        (".gitignore", "target/\n"),
        (
            "Cargo.toml",
            "[package]\nname = 'vlie-testsuite'\nversion = '0.1.0'\nedition = '2024'\n[workspace]\nmembers = []\n",
        ),
        (
            "src/lib.rs",
            "pub fn covered(x: u32) -> u32 {\n    x + 1\n}\n\n#[test]\nfn calls_product() { assert_eq!(covered(2), 3); }\n",
        ),
        (
            "tests/diagnostics.rs",
            "#[test]\nfn excluded() { panic!(\"gold runner in unit job\"); }\n",
        ),
        (
            "tests/layers.rs",
            "#[test]\nfn excluded() { panic!(\"gold runner in unit job\"); }\n",
        ),
        (
            "tests/commands.rs",
            "#[test]\nfn excluded() { panic!(\"gold runner in unit job\"); }\n",
        ),
        ("tests/commands/.gitkeep", ""),
        ("tests/layers/.gitkeep", ""),
        ("tests/diagnostics/.gitkeep", ""),
        ("tests/pipeline/.gitkeep", ""),
        (
            ".config/coverage.toml",
            "[[exclude]]\npath = '(^|/)tests/'\nreason = 'tests'\n",
        ),
        (
            ".config/nextest.toml",
            "[store]\ndir = 'target/nextest'\n[profile.coverage.junit]\npath = 'junit.xml'\n",
        ),
        (
            ".config/test-jobs.toml",
            "gold = []\n[[group]]\nname = 'Tiny crate'\npackages = ['vlie-testsuite']\n",
        ),
        (
            "Cargo.lock",
            "version = 4\n\n[[package]]\nname = 'vlie-testsuite'\nversion = '0.1.0'\n",
        ),
    ] {
        write(&root, path, text)?;
    }
    fs::copy(
        crate::support::repo_root()?.join("rust-toolchain.toml"),
        root.join("rust-toolchain.toml"),
    )?;
    git(&root, &["init", "--quiet"])?;
    git(&root, &["add", "."])?;
    git(&root, &["commit", "--quiet", "-m", "tiny"])?;
    let path = |name| scratch.path().join(name).display().to_string();
    let plan = path("plan.json");
    // Let Cargo and nextest really produce profiles. Only after nextest
    // exits, truncate the header of a copy (or of every profile). The
    // directories are those of this nested measurement, not its caller.
    let bin = scratch.path().join("bin");
    fs::create_dir(&bin)?;
    write_executable(
        bin.join("cargo"),
        r#"#!/bin/sh
set -eu
export PATH="$REAL_PATH"
cargo "$@"
if [ "${1-}:${2-}" = nextest:run ] && [ "$DAMAGE_PROFILES" != none ]; then
    dir=$(dirname "$LLVM_PROFILE_FILE")
    found=no
    for profile in "$dir"/*.profraw "$dir"/.*.profraw; do
        [ -f "$profile" ] || continue
        head -c 16 "$profile" > "$dir/bad-header.profraw"
        found=yes
        break
    done
    if [ "$found" = no ]; then
        printf 'no raw profile to damage in %s\n' "$dir" >&2
        exit 1
    fi
    if [ "$DAMAGE_PROFILES" = all ]; then
        for profile in "$dir"/*.profraw "$dir"/.*.profraw; do
            [ -f "$profile" ] || continue
            head -c 16 "$profile" > "$profile.damaged"
            mv "$profile.damaged" "$profile"
        done
    fi
fi
"#,
    )?;
    let run = |args: &[&str], damage: &str| -> Result<Output> {
        let mut command = Command::new(crate::xtask());
        command
            .args(["ci", "coverage"])
            .args(args)
            .current_dir(&root)
            .env("PATH", prepend_path(&bin)?)
            .env("REAL_PATH", std::env::var_os("PATH").context("PATH")?)
            .env("DAMAGE_PROFILES", damage)
            .env_remove("GITHUB_OUTPUT")
            .env_remove("GITHUB_STEP_SUMMARY");
        isolate_cargo_environment(&mut command, &root.join("target/custom"));
        Ok(command.output()?)
    };
    succeeded(&run(&["plan", "--mode", "full", "--out", &plan], "none")?)?;
    for damage in ["none", "one", "all"] {
        let parts = path(damage);
        let verdict = path("verdict");
        let output = run(
            &[
                "measure",
                "--plan",
                &plan,
                "--job",
                "Tiny crate",
                "--out",
                &parts,
                "--verdict",
                &verdict,
            ],
            damage,
        )?;
        if damage != "all" {
            succeeded(&output).with_context(|| format!("profiles damaged: {damage}"))?;
        }
        assert_eq!(fs::read_to_string(&verdict)?, "passed\n");
        let warnings = String::from_utf8_lossy(&output.stdout);
        if damage != "none" {
            assert!(
                warnings
                    .lines()
                    .any(|line| line.starts_with("::warning::")
                        && line.contains("bad-header.profraw")),
                "{warnings}\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let files = fs::read_dir(&parts)?.collect::<std::io::Result<Vec<_>>>()?;
        if damage == "all" {
            assert!(!output.status.success());
            assert!(
                String::from_utf8_lossy(&output.stderr).contains("cargo llvm-cov report failed")
            );
            assert!(files.is_empty());
            continue;
        }
        assert_eq!(files.len(), 1);
        let part: Value = serde_json::from_slice(&fs::read(files[0].path())?)?;
        assert_eq!(part["damaged_profiles"], json!(u64::from(damage == "one")));
        let hit = part["files"]["src/lib.rs"]["lines"]["hit"]
            .as_array()
            .context("the real coverage part has no covered lines")?;
        assert!(hit.contains(&json!(2)), "{part:#}");
        fs::remove_file(&verdict)?;
    }
    Ok(())
}
