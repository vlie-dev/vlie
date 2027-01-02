// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use parking_lot::Mutex;
use smol_str::SmolStr;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use tracing_subscriber::{Layer, layer::SubscriberExt as _};
use vlie_extension_starlark::manifest::MANIFEST_FILE;
use vlie_workspace_extensions::*;

const MAX_CONFIG_BYTES: u64 = 64 * 1024;

#[derive(Clone, Default)]
struct Refusals(Arc<Mutex<Vec<String>>>);

impl<S: tracing::Subscriber> Layer<S> for Refusals {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        if event.metadata().target() != "vlie_workspace_extensions::extensions" {
            return;
        }
        struct Reasons<'a>(&'a mut Vec<String>);
        impl tracing::field::Visit for Reasons<'_> {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                if field.name() == "reason" {
                    self.0.push(format!("{value:?}"));
                }
            }
        }
        event.record(&mut Reasons(&mut self.0.lock()));
    }
}

fn read_with_refusals(root: &Path, names: &ConfigNames) -> (ExtensionConfig, Vec<String>) {
    let refusals = Refusals::default();
    let subscriber = tracing_subscriber::registry().with(refusals.clone());
    let config =
        tracing::subscriber::with_default(subscriber, || read_extension_config(root, names));
    let reasons = refusals.0.lock().clone();
    (config, reasons)
}

fn read_import_with_refusals(root: &Path, target: &str) -> (ExtensionConfig, Vec<String>) {
    std::fs::write(root.join("lombok.config"), format!("import {target}\n")).unwrap();
    read_with_refusals(
        root,
        &ConfigNames::from_keywords(BTreeMap::from([(
            "lombok.config".into(),
            Some("import".into()),
        )])),
    )
}

const MANIFEST: &str = r#"
[extension]
id = "lombok"
version = "2.0.0"
api = ">=1.0, <2.0"
kinds = ["plugin"]

[plugin]
entry = "main.star"

[enable]
always = true
"#;

fn write_extension(root: &Path, dir: &str, manifest: &str) {
    let dir = root.join(PROJECT_EXTENSIONS_DIR).join(dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(MANIFEST_FILE), manifest).unwrap();
    std::fs::write(
        dir.join("main.star"),
        "PLUGIN = plugin(annotations = [], members = lambda cls: [])\n",
    )
    .unwrap();
}

#[test]
fn configuration_files_are_read_as_untrusted_input() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let write = |rel: &str, bytes: &[u8]| {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    };
    write("lombok.config", b"lombok.accessors.chain = true\n");
    write("src/p/lombok.config", b"config.stopBubbling = true\n");
    write("src/q/lombok.config", &[0xff, 0xfe]);
    write(
        "src/r/lombok.config",
        &vec![b'#'; MAX_CONFIG_BYTES as usize + 1],
    );
    write(".hidden/lombok.config", b"x = y\n");
    write("build/lombok.config", b"x = y\n");
    write("src/other.config", b"x = y\n");
    let names = ConfigNames::from_keywords(BTreeMap::from([("lombok.config".into(), None)]));
    let (config, skipped) = read_with_refusals(root, &names);
    let files = config.files;
    let canonical = std::fs::canonicalize(root).unwrap();
    let rel: Vec<String> = files
        .iter()
        .map(|f| {
            f.dir
                .strip_prefix(vlie_core::logical_path(&canonical).as_str())
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(rel, ["", "/src/p"]);
    assert_eq!(skipped.len(), 2, "{skipped:?}");
    assert!(skipped.iter().any(|s| s.contains("isn't UTF-8")));
    assert!(skipped.iter().any(|s| s.contains("larger than")));
}

/// REQ-8810: an import never reads a file whose content isn't the length
/// it reports, such as a `/proc` file holding the process environment.
#[cfg(target_os = "linux")]
#[test]
fn a_procfs_file_is_not_read_as_configuration() {
    let tmp = tempfile::tempdir().unwrap();
    let (config, skipped) = read_import_with_refusals(tmp.path(), "/proc/self/environ");
    assert!(config.imported.is_empty());
    assert_eq!(skipped.len(), 1);
}

/// A missing directory before a parent component must not turn `..`
/// into an extra directory in the recorded import path.
#[test]
fn watch_coverage_missing_import_normalizes_parent_components() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let src = root.join("src");
    std::fs::create_dir(&src).unwrap();
    std::fs::write(
        src.join("lombok.config"),
        "import ../missing/sub/../lombok.properties\n",
    )
    .unwrap();
    let names = ConfigNames::from_keywords(BTreeMap::from([(
        SmolStr::new("lombok.config"),
        Some("import".into()),
    )]));
    let config = read_extension_config(&root, &names);
    let imported = root.join("missing").join("lombok.properties");
    assert!(
        config.watched_paths().contains(&imported),
        "{:?}",
        config.watched_paths()
    );
    assert!(config.imported.is_empty());
    std::fs::create_dir(imported.parent().unwrap()).unwrap();
    std::fs::write(&imported, "lombok.addLombokGeneratedAnnotation = true\n").unwrap();
    let recovered = read_extension_config(&root, &names);
    assert_eq!(recovered.watched_paths(), config.watched_paths());
    assert_eq!(recovered.imported.len(), 1);
    assert_eq!(
        recovered.imported[0].text.as_ref(),
        "lombok.addLombokGeneratedAnnotation = true\n"
    );
}

/// Imports follow a directory link before its parent, and watch missing
/// names relative to that same physical directory.
#[test]
fn imports_follow_link_parents_before_normalizing_missing_suffixes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let real = root.join("real");
    let child = real.join("child");
    std::fs::create_dir_all(&child).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&child, root.join("link")).unwrap();
    #[cfg(windows)]
    {
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(tmp.path().join("link"))
            .arg(tmp.path().join("real").join("child"))
            .status()
            .unwrap();
        assert!(status.success());
    }
    let src = root.join("src");
    std::fs::create_dir(&src).unwrap();
    std::fs::write(
        src.join("lombok.config"),
        "import ../link/../existing.properties\nimport ../link/../missing/sub/../new.properties\n",
    )
    .unwrap();
    let existing = real.join("existing.properties");
    std::fs::write(&existing, "from = real\n").unwrap();
    std::fs::write(root.join("existing.properties"), "from = wrong\n").unwrap();
    let missing = real.join("missing").join("new.properties");
    let names = ConfigNames::from_keywords(BTreeMap::from([(
        SmolStr::new("lombok.config"),
        Some("import".into()),
    )]));
    let config = read_extension_config(&root, &names);
    assert_eq!(config.imported.len(), 1);
    assert_eq!(config.imported[0].text.as_ref(), "from = real\n");
    let watched = BTreeSet::from([src.join("lombok.config"), existing, missing.clone()]);
    assert_eq!(config.watched_paths(), watched);

    std::fs::create_dir_all(missing.parent().unwrap()).unwrap();
    std::fs::write(missing, "from = created\n").unwrap();
    let recovered = read_extension_config(&root, &names);
    assert_eq!(recovered.watched_paths(), watched);
    assert_eq!(recovered.imported.len(), 2);
    assert_eq!(recovered.imported[1].text.as_ref(), "from = created\n");
}

/// REQ-1498: an import line names a file relative to its own, an
/// absolute one, one through an environment variable and an archive's
/// entry; each is read once, a cycle ends, and a missing file is skipped.
#[test]
fn import_lines_read_the_files_they_name() {
    use std::io::Write as _;
    let tmp = tempfile::TempDir::new().unwrap();
    let outside = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let write = |dir: &Path, rel: &str, text: &str| {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let archive = outside.path().join("conf.jar");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
    zip.start_file(
        "lombok/base.config",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    zip.write_all(b"from = archive\n").unwrap();
    zip.finish().unwrap();
    write(outside.path(), "abs.config", "from = absolute\n");
    write(outside.path(), "env.config", "from = env\n");
    write(root, "shared/a.config", "import b.config\nfrom = a\n");
    write(root, "shared/b.config", "import a.config\nfrom = b\n");
    let outside_dir = outside.path().to_string_lossy().into_owned();
    let env = |name: &str| match name {
        "VLIE_TEST_CONFIG_DIR" => Ok(outside_dir.clone()),
        _ => Err(std::env::VarError::NotPresent),
    };
    write(
        root,
        "src/lombok.config",
        &format!(
            "import ../shared/a.config\nimport {}\nimport <VLIE_TEST_CONFIG_DIR>/env.config\nimport {}!/lombok/base.config\nimport missing.config\n",
            outside.path().join("abs.config").display(),
            archive.display(),
        ),
    );
    let names = ConfigNames::from_keywords(BTreeMap::from([(
        SmolStr::new("lombok.config"),
        Some("import".into()),
    )]));
    let config = read_extension_config_with_env(root, &names, &env);
    let [file] = &config.files[..] else {
        panic!("{:?}", config.files);
    };
    assert_eq!(file.imports.len(), 5, "{:?}", file.imports);
    let texts: Vec<&str> = config.imported.iter().map(|f| f.text.trim()).collect();
    assert_eq!(
        texts,
        [
            "import b.config\nfrom = a",
            "from = absolute",
            "from = env",
            "from = archive",
            "import a.config\nfrom = b",
        ]
    );
    // b.config names a.config back, which isn't read again.
    assert_eq!(config.imported[4].imports.len(), 1);
    assert!(
        config.imported[3]
            .path()
            .ends_with("conf.jar!/lombok/base.config")
    );
    assert_eq!(config.watched_paths().len(), 7);
    assert!(
        config
            .watched_paths()
            .contains(&vlie_vfs::Vfs::canonical_path(
                &root.join("src/missing.config")
            ))
    );
    write(root, "src/missing.config", "from = created\n");
    let recovered = read_extension_config_with_env(root, &names, &env);
    assert!(
        recovered
            .imported
            .iter()
            .any(|file| file.text.as_ref() == "from = created\n")
    );
    assert_eq!(recovered.watched_paths(), config.watched_paths());
}

#[test]
fn config_names_respects_trust_and_preserves_import_keyword() {
    let tmp = tempfile::tempdir().unwrap();
    let manifest = r#"
[extension]
id = "custom-ext"
version = "0.1.0"
api = ">=1.0, <2.0"
kinds = ["plugin"]

[plugin]
entry = "main.star"
config = ["custom.config", "lombok.config"]

[enable]
always = true
"#;
    write_extension(tmp.path(), "custom", manifest);
    let untrusted = ConfigNames::for_workspace(tmp.path(), ExtensionTrust::Untrusted);
    assert!(!untrusted.contains("custom.config"));
    assert!(untrusted.contains("lombok.config"));

    let trusted = ConfigNames::for_workspace(tmp.path(), ExtensionTrust::Trusted);
    assert!(trusted.contains("custom.config"));
    assert_eq!(
        trusted.import_keyword("lombok.config"),
        Some("import"),
        "merging a None import keyword must not erase an existing Some(import)"
    );

    let notice = skipped_extensions_notice(
        &[tmp.path().join(".vlie/extensions/custom")],
        vlie_project_model::TrustPolicy::UserList,
    );
    assert!(
        !notice.contains("  "),
        "notice must not have double spaces: {notice}"
    );
}

#[test]
fn oversized_multibyte_source_and_missing_config_error_messages_are_accurate() {
    let tmp = tempfile::tempdir().unwrap();
    // Multi-byte UTF-8 file slightly over MAX_SOURCE_BYTES: truncating at
    // MAX_SOURCE_BYTES + 1 splits a 3-byte char, yet must report "larger than".
    let big = tmp.path().join("big.star");
    let chunk = "€".repeat(vlie_extension_starlark::manifest::MAX_SOURCE_BYTES / 3 + 2);
    std::fs::write(&big, chunk).unwrap();
    let err = read_source_file(&big).unwrap_err();
    assert!(err.contains("larger than"), "{err}");

    // Non-existent path passed to read_config_file reports "can't read", not "larger than".
    let (config, skipped) = read_import_with_refusals(tmp.path(), "missing.config");
    assert!(config.imported.is_empty());
    assert_eq!(skipped.len(), 1);
    assert!(skipped[0].contains("can't read"), "{skipped:?}");
}

#[cfg(unix)]
#[test]
fn symlinked_extensions_dir_and_subdir_are_refused() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join(MANIFEST_FILE), MANIFEST).unwrap();
    std::fs::write(
        outside.path().join("main.star"),
        "PLUGIN = plugin(annotations = [], members = lambda cls: [])\n",
    )
    .unwrap();

    let ext_root = tmp.path().join(PROJECT_EXTENSIONS_DIR);
    std::fs::create_dir_all(&ext_root).unwrap();
    symlink(outside.path(), ext_root.join("linked-ext")).unwrap();

    let collected = collect_extensions(tmp.path(), ExtensionTrust::Trusted);
    assert_eq!(collected.refused.len(), 1, "{:?}", collected.refused);
    assert!(collected.refused[0].reason.contains("symbolic link"));

    // Untrusted workspaces also report symlink refusals instead of dropping them.
    let untrusted = collect_extensions(tmp.path(), ExtensionTrust::Untrusted);
    assert_eq!(untrusted.refused.len(), 1, "{:?}", untrusted.refused);
    assert!(untrusted.refused[0].reason.contains("symbolic link"));

    // Symlinked `.vlie/extensions` directory itself is also refused.
    let tmp2 = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp2.path().join(".vlie")).unwrap();
    symlink(outside.path(), tmp2.path().join(PROJECT_EXTENSIONS_DIR)).unwrap();
    let collected2 = collect_extensions(tmp2.path(), ExtensionTrust::Trusted);
    assert_eq!(collected2.refused.len(), 1, "{:?}", collected2.refused);
    assert!(collected2.refused[0].reason.contains("symbolic link"));

    // A symlinked `.vlie` with no `extensions` subdirectory behind it does
    // not emit a refusal warning.
    let tmp3 = tempfile::tempdir().unwrap();
    let empty_vlie = tempfile::tempdir().unwrap();
    symlink(empty_vlie.path(), tmp3.path().join(".vlie")).unwrap();
    let collected3 = collect_extensions(tmp3.path(), ExtensionTrust::Trusted);
    assert!(collected3.refused.is_empty(), "{:?}", collected3.refused);

    // Non-regular archive path (directory) fails the archive file-type check.
    let dir_archive = tempfile::tempdir().unwrap();
    let (config, skipped) = read_import_with_refusals(
        tmp.path(),
        &format!("{}!/lombok.config", dir_archive.path().display()),
    );
    assert!(config.imported.is_empty());
    assert_eq!(skipped.len(), 1);
    assert!(skipped[0].contains("isn't a regular file"), "{skipped:?}");
}

#[test]
fn config_names_distinguishes_a_missing_name_from_one_without_imports() {
    let names = ConfigNames::from_keywords(BTreeMap::from([
        ("z.config".into(), Some("include".into())),
        ("a.config".into(), None),
    ]));
    assert_eq!(
        names.names().map(SmolStr::as_str).collect::<Vec<_>>(),
        ["a.config", "z.config"]
    );
    assert!(names.contains("a.config"));
    assert_eq!(names.import_keyword("a.config"), None);
    assert!(names.contains("z.config"));
    assert_eq!(names.import_keyword("z.config"), Some("include"));
    assert!(!names.contains("absent.config"));
    assert_eq!(names.import_keyword("absent.config"), None);
}

#[test]
fn watched_paths_collapses_archive_entries_and_includes_missing_imports() {
    use std::path::PathBuf;
    use std::sync::Arc;
    use vlie_salsa::ExtensionConfigFile;

    let config = ExtensionConfig {
        root: "workspace".into(),
        files: Arc::from([ExtensionConfigFile {
            dir: "workspace".into(),
            name: "main.config".into(),
            text: Arc::from(""),
            imports: Box::from([
                SmolStr::new("workspace/missing.config"),
                SmolStr::new("workspace/config.jar!/a.config"),
                SmolStr::new("workspace/config.jar!/b.config"),
            ]),
        }]),
        imported: Arc::from([ExtensionConfigFile {
            dir: "workspace/config.jar!".into(),
            name: "a.config".into(),
            text: Arc::from(""),
            imports: Box::from([SmolStr::new("workspace/main.config")]),
        }]),
    };
    assert_eq!(
        config.watched_paths(),
        BTreeSet::from([
            PathBuf::from("workspace/config.jar"),
            PathBuf::from("workspace/main.config"),
            PathBuf::from("workspace/missing.config"),
        ])
    );
    assert!(ExtensionConfig::default().watched_paths().is_empty());
}

#[test]
fn archive_import_limits_apply_to_declared_size_and_actual_content() {
    use std::io::Write as _;
    use zip::write::SimpleFileOptions;

    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("config.zip");
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
    for (name, len) in [
        ("exact.config", MAX_CONFIG_BYTES),
        ("oversized.config", MAX_CONFIG_BYTES + 1),
    ] {
        zip.start_file(name, options).unwrap();
        zip.write_all(&vec![b'a'; len as usize]).unwrap();
    }
    zip.finish().unwrap();
    let target =
        |entry: &str| read_import_with_refusals(tmp.path(), &format!("config.zip!/{entry}"));
    let (accepted, skipped) = target("exact.config");
    assert_eq!(accepted.imported[0].text.len(), MAX_CONFIG_BYTES as usize);
    assert!(skipped.is_empty());
    for (name, reason) in [
        ("oversized.config", "larger than"),
        ("missing.config", "can't read"),
    ] {
        let (config, skipped) = target(name);
        assert!(config.imported.is_empty());
        assert_eq!(skipped.len(), 1);
        assert!(skipped[0].contains(reason), "{skipped:?}");
    }

    // Small data with a forged uncompressed size must be refused
    // before allocating or decoding the advertised expanded content.
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.start_file("forged.config", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"tiny").unwrap();
    let mut bytes = zip.finish().unwrap().into_inner();
    let size = (MAX_CONFIG_BYTES as u32 + 1).to_le_bytes();
    let central = bytes
        .windows(4)
        .position(|w| w == [0x50, 0x4b, 1, 2])
        .unwrap();
    bytes[22..26].copy_from_slice(&size);
    bytes[central + 24..central + 28].copy_from_slice(&size);
    std::fs::write(&archive, bytes).unwrap();
    let (config, skipped) = target("forged.config");
    assert!(config.imported.is_empty());
    assert_eq!(skipped.len(), 1);
    assert!(skipped[0].contains("larger than"), "{skipped:?}");
}

#[test]
fn home_expansion_and_unset_environment_do_not_create_watch_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let home = root.join("home");
    std::fs::create_dir(&home).unwrap();
    std::fs::write(home.join("base.config"), "from home").unwrap();
    std::fs::write(
        root.join("lombok.config"),
        concat!(
            "import ~/base.config\n",
            "import <MISSING>/base.config\n",
            "import <SET>/base.config\n",
            "import\n",
            "imported no.config\n"
        ),
    )
    .unwrap();
    let names = ConfigNames::from_keywords(BTreeMap::from([(
        "lombok.config".into(),
        Some("import".into()),
    )]));
    let env = |name: &str| match name {
        "SET" | "HOME" => Ok(home.to_string_lossy().into_owned()),
        _ => Err(std::env::VarError::NotPresent),
    };
    let config = read_extension_config_with_env(&root, &names, &env);
    assert_eq!(config.imported.len(), 1);
    assert_eq!(&*config.imported[0].text, "from home");
    assert_eq!(config.files[0].imports.len(), 2);
    let missing_home =
        read_extension_config_with_env(&root, &names, &|_| Err(std::env::VarError::NotPresent));
    assert!(missing_home.imported.is_empty());
    assert!(missing_home.files[0].imports.is_empty());
    assert_eq!(
        missing_home.watched_paths(),
        BTreeSet::from([root.join("lombok.config")])
    );
}

#[test]
fn configuration_file_limit_includes_transitive_imports_and_discovered_files() {
    use std::fmt::Write as _;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut imports = String::new();
    let mut names = BTreeSet::new();
    for idx in 0..1001 {
        let name = format!("f{idx:04}.config");
        std::fs::write(root.join(&name), "from = imported").unwrap();
        writeln!(imports, "import {name}").unwrap();
        names.insert(SmolStr::new(name));
    }
    let names = ConfigNames::from_keywords(names.into_iter().map(|name| (name, None)).collect());
    let (config, skipped) = read_with_refusals(&root, &names);
    let files = config.files;
    assert_eq!(files.len(), 1000);
    assert_eq!(files.last().unwrap().name, "f0999.config");
    assert_eq!(skipped.len(), 1);
    assert!(skipped[0].contains("f1000.config"));
    std::fs::write(root.join("lombok.config"), imports).unwrap();
    let names = ConfigNames::from_keywords(BTreeMap::from([(
        "lombok.config".into(),
        Some("import".into()),
    )]));
    let config = read_extension_config(&root, &names);
    assert_eq!(config.files.len(), 1);
    assert_eq!(config.imported.len(), 999);
    assert_eq!(config.imported.last().unwrap().name, "f0998.config");
    assert_eq!(config.watched_paths().len(), 1002);
}
