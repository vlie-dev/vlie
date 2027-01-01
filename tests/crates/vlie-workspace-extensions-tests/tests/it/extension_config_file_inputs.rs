// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use smol_str::SmolStr;
use vlie_extension_starlark::manifest::MANIFEST_FILE;
use vlie_workspace_extensions::extensions::*;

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
        let names = BTreeSet::from([SmolStr::new("lombok.config")]);
        let (files, skipped) = collect_config_files(root, &names);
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
        let path = Path::new("/proc/self/environ");
        assert!(read_config_file(path).is_err());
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
        let names = ConfigNames::from_keywords(BTreeMap::from([(SmolStr::new("lombok.config"), Some("import".into()))]));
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
        let names = ConfigNames::from_keywords(BTreeMap::from([(SmolStr::new("lombok.config"), Some("import".into()))]));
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
        let missing = tmp.path().join("missing.config");
        let err = read_config_file(&missing).unwrap_err();
        assert!(err.contains("can't read"), "{err}");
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
        let source = ImportTarget {
            disk: dir_archive.path().to_path_buf(),
            entry: Some("lombok.config".into()),
        };
        let err = source.read().unwrap_err();
        assert!(err.contains("isn't a regular file"), "{err}");
    }
