// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The installer's decisions, with `curl`, `tar`, `unzip` and the build
//! commands played by a script.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use vlie_bench_harness::install::{
    JdkPin, JdkPlatform, ensure_in, ensure_jdk_in, fetch_within, platform_key, prune_in,
};
use vlie_bench_harness::servers::{Description, Download, Source};
use vlie_core::process::{ProcessOutput, ProcessRequest, ProcessRunner};

/// The SHA-256 of `archive bytes`, worked out with `sha256sum`.
const SHA: &str = "cc9c340301ad4ba5e54aa24b442ff938d1ed84f7f32c4c5a73773c58af37bd1b";

/// Tools that download fixed bytes and unpack fixed files.
#[derive(Default)]
struct Tools {
    /// Files an unpack creates, relative to the directory unpacked into.
    unpacks: Vec<&'static str>,
    /// The program that fails, with this exit code.
    fails: Option<(&'static str, Option<i32>)>,
    ran: Mutex<Vec<ProcessRequest>>,
}

impl Tools {
    fn unpacking(files: &[&'static str]) -> Self {
        Self {
            unpacks: files.to_vec(),
            ..Self::default()
        }
    }

    fn programs(&self) -> Vec<String> {
        self.ran
            .lock()
            .iter()
            .map(|r| r.program.display().to_string())
            .collect()
    }
}

/// The argument that follows `flag`.
fn after(request: &ProcessRequest, flag: &str) -> PathBuf {
    let at = request.args.iter().position(|a| a == flag).unwrap();
    PathBuf::from(&request.args[at + 1])
}

impl ProcessRunner for Tools {
    fn output(&self, request: &ProcessRequest) -> std::io::Result<ProcessOutput> {
        self.ran.lock().push(request.clone());
        let program = request.program.to_str().unwrap_or_default();
        let failing = self.fails.filter(|(failing, _)| *failing == program);
        match program {
            "curl" => std::fs::write(after(request, "-o"), "archive bytes")?,
            "tar" | "unzip" => {
                let into = after(request, if program == "tar" { "-C" } else { "-d" });
                for file in &self.unpacks {
                    let path = into.join(file);
                    std::fs::create_dir_all(path.parent().unwrap())?;
                    std::fs::write(path, "")?;
                }
            }
            _ => {}
        }
        Ok(ProcessOutput {
            success: failing.is_none(),
            code: failing.map_or(Some(0), |(_, code)| code),
            stdout: Vec::new(),
            stderr: Vec::new(),
        })
    }
}

fn description(url: &str) -> Description {
    let mut description = vlie_bench_harness_tests::minimal_description();
    description.install.source = Source::Archive(Download {
        url: url.to_owned(),
        sha256: Some(SHA.to_owned()),
        strip: 0,
    });
    description.install.entry = "bin/server".to_owned();
    description
}

const TGZ: &str = "https://example.org/s.tar.gz";

fn install(root: &Path, description: &Description, tools: &Tools) -> anyhow::Result<PathBuf> {
    ensure_in(root, description, Path::new("/repo"), None, tools)
}

#[test]
fn an_archive_is_unpacked_with_the_tool_its_name_asks_for() {
    for (url, vsix, tool) in [
        (TGZ, false, Some("tar")),
        ("https://example.org/S.TGZ", false, Some("tar")),
        ("https://example.org/s.zip", false, Some("unzip")),
        ("https://example.org/s.VSIX", false, Some("unzip")),
        ("https://example.org/vspackage", true, Some("unzip")),
        ("https://example.org/s.tar.xz", false, None),
    ] {
        let root = tempfile::tempdir().unwrap();
        let mut description = description(url);
        if vsix {
            let download = description.install.source.download().unwrap().clone();
            description.install.source = Source::Vsix(download);
        }
        let tools = Tools::unpacking(&["bin/server"]);
        let installed = install(root.path(), &description, &tools);
        match tool {
            Some(tool) => {
                let dir = installed.unwrap();
                assert!(dir.join("bin/server").is_file(), "{url}");
                assert_eq!(tools.programs(), ["curl", tool], "{url}");
            }
            None => {
                assert!(installed.is_err(), "{url}");
                assert_eq!(tools.programs(), ["curl"], "{url}");
                let left = std::fs::read_dir(root.path().join("example"));
                assert_eq!(left.unwrap().count(), 0, "{url}");
            }
        }
    }
}

#[test]
fn an_installation_is_reused_until_what_made_it_changes() {
    let root = tempfile::tempdir().unwrap();
    let tools = Tools::unpacking(&["bin/server", "bin/other"]);
    let description = description(TGZ);
    let dir = install(root.path(), &description, &tools).unwrap();
    assert_eq!(dir, root.path().join("example/1.0.0"));
    assert_eq!(install(root.path(), &description, &tools).unwrap(), dir);
    assert_eq!(tools.programs(), ["curl", "tar"], "reused without tools");

    type DescriptionChange = (&'static str, fn(&mut Description));
    let changes: [DescriptionChange; 3] = [
        ("entry", |d| d.install.entry = "bin/other".to_owned()),
        ("build", |d| d.install.build = vec![vec!["make".to_owned()]]),
        ("strip", |d| {
            if let Source::Archive(download) = &mut d.install.source {
                download.strip = 1;
            }
        }),
    ];
    for (name, change) in changes {
        let root = tempfile::tempdir().unwrap();
        let tools = Tools::unpacking(&["top/bin/server", "top/bin/other"]);
        let mut first = description.clone();
        first.install.entry = "top/bin/server".to_owned();
        install(root.path(), &first, &tools).unwrap();
        change(&mut first);
        if name == "entry" {
            first.install.entry = "top/bin/other".to_owned();
        }
        let before = tools.programs().len();
        // Stripping moves the files up, so the entry is the shorter one.
        if name == "strip" {
            first.install.entry = "bin/server".to_owned();
        }
        install(root.path(), &first, &tools).unwrap();
        assert!(tools.programs().len() > before, "{name} installs again");
    }
}

#[test]
fn an_installation_whose_entry_is_gone_is_made_again() {
    let root = tempfile::tempdir().unwrap();
    let tools = Tools::unpacking(&["bin/server"]);
    let description = description(TGZ);
    let dir = install(root.path(), &description, &tools).unwrap();
    std::fs::remove_file(dir.join("bin/server")).unwrap();
    install(root.path(), &description, &tools).unwrap();
    assert_eq!(tools.programs(), ["curl", "tar", "curl", "tar"]);
}

#[test]
fn every_failure_leaves_no_installation_behind() {
    for (name, fails, files) in [
        ("download", Some(("curl", Some(22))), &["bin/server"][..]),
        ("unpack", Some(("tar", Some(2))), &["bin/server"]),
        ("build", Some(("make", None)), &["bin/server"]),
        ("entry", None, &["bin/else"]),
    ] {
        let root = tempfile::tempdir().unwrap();
        let mut tools = Tools::unpacking(files);
        tools.fails = fails;
        let mut description = description(TGZ);
        description.install.build = vec![vec!["make".to_owned()]];
        assert!(
            install(root.path(), &description, &tools).is_err(),
            "{name}"
        );
        let left = std::fs::read_dir(root.path().join("example")).unwrap();
        assert_eq!(left.count(), 0, "{name}");
    }
}

#[test]
fn a_download_with_another_digest_is_refused_and_not_unpacked() {
    let root = tempfile::tempdir().unwrap();
    let tools = Tools::unpacking(&["bin/server"]);
    let mut description = description(TGZ);
    if let Source::Archive(download) = &mut description.install.source {
        download.sha256 = Some("1".repeat(64));
    }
    let error = install(root.path(), &description, &tools).unwrap_err();
    assert!(error.to_string().contains(SHA), "{error}");
    assert_eq!(tools.programs(), ["curl"]);
    let left = std::fs::read_dir(root.path().join("example")).unwrap();
    assert_eq!(left.count(), 0);
}

#[test]
fn a_download_that_is_not_pinned_runs_nothing() {
    let root = tempfile::tempdir().unwrap();
    let tools = Tools::default();
    let mut description = description(TGZ);
    if let Source::Archive(download) = &mut description.install.source {
        download.sha256 = None;
    }
    assert!(install(root.path(), &description, &tools).is_err());
    assert!(tools.programs().is_empty());
}

#[test]
fn stripping_needs_exactly_one_directory_at_each_level() {
    for (files, strip, ok) in [
        (&["a/b/bin/server"][..], 2, true),
        (&["a/bin/server", "c/x"], 1, false),
        (&["only"], 1, false),
    ] {
        let root = tempfile::tempdir().unwrap();
        let tools = Tools::unpacking(files);
        let mut description = description(TGZ);
        if let Source::Archive(download) = &mut description.install.source {
            download.strip = strip;
        }
        let got = install(root.path(), &description, &tools);
        assert_eq!(got.is_ok(), ok, "files: {files:?}");
    }
}

#[test]
fn a_build_runs_in_the_installation_with_the_shared_jdk() {
    let root = tempfile::tempdir().unwrap();
    let tools = Tools::unpacking(&["bin/server"]);
    let mut description = description(TGZ);
    description.install.build = vec![
        Vec::new(),
        vec!["{jdk}/bin/tool".to_owned(), "--in={install}".to_owned()],
    ];
    let jdk = Path::new("/shared/jdk");
    let dir = ensure_in(
        root.path(),
        &description,
        Path::new("/repo"),
        Some(jdk),
        &tools,
    )
    .unwrap();
    let ran = tools.ran.lock();
    assert_eq!(ran.len(), 3, "an empty command runs nothing");
    let build = &ran[2];
    assert_eq!(build.program, Path::new("/shared/jdk/bin/tool"));
    assert_eq!(
        build.args,
        [OsString::from(format!("--in={}", dir.display()))]
    );
    assert_eq!(build.current_dir.as_deref(), Some(dir.as_path()));
    assert_eq!(build.envs[0], ("JAVA_HOME".into(), "/shared/jdk".into()));
    assert_eq!(
        std::env::split_paths(&build.envs[1].1).next(),
        Some(jdk.join("bin"))
    );
}

#[test]
fn a_checkout_server_is_built_in_place_and_never_downloaded() {
    let repo = tempfile::tempdir().unwrap();
    std::fs::create_dir(repo.path().join("bin")).unwrap();
    let mut description = description(TGZ);
    description.install.source = Source::Workspace;
    description.install.build = vec![vec!["make".to_owned()]];
    let tools = Tools::default();
    let build =
        |tools: &Tools| ensure_in(Path::new("/unused"), &description, repo.path(), None, tools);
    assert!(build(&tools).is_err(), "the build made no entry");
    std::fs::write(repo.path().join("bin/server"), "").unwrap();
    assert_eq!(build(&tools).unwrap(), repo.path());
    assert_eq!(tools.programs(), ["make", "make"]);
}

#[test]
fn a_download_asks_curl_to_follow_decode_and_give_up_on_a_stall() {
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("saved");
    let tools = Tools::default();
    fetch_within("https://example.org/x", &to, 9, &tools).unwrap();
    let args: Vec<String> = tools.ran.lock()[0]
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let expected = format!(
        "-fL --compressed --retry 2 --progress-bar --connect-timeout 9 \
         --speed-limit 1 --speed-time 9 -o {} https://example.org/x",
        to.display()
    );
    assert_eq!(args.join(" "), expected);
}

#[test]
fn a_failed_download_removes_what_it_saved() {
    for (code, ending) in [(Some(22), "exit status: 22"), (None, "signal")] {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("saved");
        let tools = Tools {
            fails: Some(("curl", code)),
            ..Tools::default()
        };
        let error = fetch_within("u", &to, 1, &tools).unwrap_err();
        assert!(error.to_string().contains(ending), "{error}");
        assert!(!to.exists());
    }
}

fn pin(home: &str) -> JdkPin {
    JdkPin {
        vendor: "V".into(),
        release: "jdk-1+2".into(),
        source: String::new(),
        platforms: BTreeMap::from([(
            platform_key(),
            JdkPlatform {
                url: TGZ.into(),
                sha256: Some(SHA.into()),
                strip: 0,
                home: home.into(),
            },
        )]),
    }
}

#[test]
fn a_jdk_home_is_the_one_the_pin_names_and_needs_a_java() {
    for (home, files, ok) in [
        ("", "bin/java", true),
        ("Contents/Home", "Contents/Home/bin/java", true),
        ("Contents/Home", "bin/java", false),
    ] {
        let root = tempfile::tempdir().unwrap();
        let tools = Tools::unpacking(&[files]);
        let got = ensure_jdk_in(root.path(), &pin(home), &tools);
        let release = root.path().join("jdk/jdk-1+2");
        if ok {
            assert_eq!(got.unwrap(), release.join(home), "{home}");
        } else {
            assert!(got.is_err(), "{home}");
            assert!(!release.exists(), "{home}");
        }
    }
}

#[test]
fn a_platform_without_a_pin_is_refused_naming_the_ones_pinned() {
    let mut pin = pin("");
    let platform = pin.platforms.remove(&platform_key()).unwrap();
    pin.platforms.insert("plan9-mips".into(), platform);
    let tools = Tools::default();
    let error = ensure_jdk_in(Path::new("/unused"), &pin, &tools).unwrap_err();
    assert!(error.to_string().contains("plan9-mips"), "{error}");
    assert!(tools.programs().is_empty());
}

/// A version is a directory name, with other characters replaced, so pruning
/// keeps the directory installing made.
#[test]
fn pruning_keeps_the_directory_a_pinned_version_installs_in() {
    let root = tempfile::tempdir().unwrap();
    let tools = Tools::unpacking(&["bin/server"]);
    let mut description = description(TGZ);
    description.version = "v 1/2+b_3-x".into();
    let dir = install(root.path(), &description, &tools).unwrap();
    assert_eq!(dir, root.path().join("example/v_1_2+b_3-x"));
    std::fs::write(root.path().join("example/v_1_2+b_3-x.download"), "abc").unwrap();
    std::fs::write(root.path().join("stray"), "12").unwrap();
    let removed = prune_in(root.path(), &[description], "jdk-1").unwrap();
    assert_eq!(removed, 5);
    assert!(dir.join("bin/server").is_file());
}
