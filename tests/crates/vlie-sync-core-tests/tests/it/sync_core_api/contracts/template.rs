// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;
    use vlie_sync_core::{BuildTool, ProjectConfig, fingerprint::Inputs, template::*};
    use vlie_test_mocks::{MemoryWorkspaceSource, template_cache::MemoryTemplateCache};

    fn roots() -> Roots {
        Roots {
            canonical: "/w/repo".into(),
            given: Some("/link/repo".into()),
        }
    }

    #[test]
    fn a_path_under_the_root_takes_a_token_wherever_an_option_holds_it() {
        let roots = roots();
        for (text, expected) in [
            ("/w/repo", "${vlie:root}"),
            ("/w/repo/target", "${vlie:root}/target"),
            ("-Xplugin=/w/repo/a.jar", "-Xplugin=${vlie:root}/a.jar"),
            (
                "/w/repo/a.jar:/link/repo/b.jar",
                "${vlie:root}/a.jar:${vlie:given-root}/b.jar",
            ),
            ("/w/repo-2/a.jar", "/w/repo-2/a.jar"),
            ("/mnt/w/repo.bak", "/mnt/w/repo.bak"),
        ] {
            let tokenized = roots.tokenize(text);
            assert_eq!(tokenized, expected);
            assert_eq!(roots.expand(&tokenized), text);
            assert!(!roots.names_root(&tokenized), "{tokenized}");
        }
    }

    #[test]
    fn a_path_field_under_the_root_is_relative() {
        let roots = roots();
        for (path, stored) in [
            ("/w/repo", "."),
            ("/w/repo/build/classes", "build/classes"),
            ("/link/repo/a.jar", "${vlie:given-root}/a.jar"),
            ("/w/repo-2/a.jar", "/w/repo-2/a.jar"),
        ] {
            let relative = roots.relative(path);
            assert_eq!(relative.as_deref(), Some(stored));
            assert_eq!(roots.absolute(&roots.expand(stored)), path);
        }
        assert_eq!(roots.relative("relative/a.jar"), None);
    }

    #[test]
    fn a_root_glued_to_other_text_is_still_named() {
        let roots = roots();
        for text in ["-I/w/repo/include", "file:///w/repo/a", "/mnt/w/repo/a"] {
            assert!(roots.names_root(&roots.tokenize(text)), "{text}");
        }
    }

    #[cfg(unix)]
    fn config(module: &str) -> ProjectConfig {
        serde_json::from_str(&format!(r#"{{"version": 3, "modules": [{module}]}}"#))
            .expect("the fixture is a model")
    }

    #[cfg(unix)]
    fn output(path: &str) -> ProjectConfig {
        config(&format!(
            r#"{{"id": ":a", "source_roots": [], "compilations": [
                {{"name": "main", "source_roots": [], "scopes": [], "java_output": "{path}"}}]}}"#
        ))
    }

    /// A build that names its checkout where nothing can stand for it, or
    /// writes outside it, gets no model template: outside by name, through a
    /// parent component or through a link.
    #[cfg(unix)]
    #[test]
    fn a_checkout_dependent_model_has_no_template() {
        let root = Path::new("/virtual/root");
        let mut source = MemoryWorkspaceSource::new(root);
        source.directory(root.join("build"));
        source.directory("/virtual/elsewhere");
        source.link(root.join("linked"), "/virtual/elsewhere");
        source.link(root.join("dangling"), "/virtual/nowhere");
        source.file(root.join("blocking"), "file");
        let roots = Roots::of_from(&source, root).expect("the root resolves");
        let at = |rel: &str| format!("{}/{rel}", root.display());

        assert!(template_of_from(&source, root, &roots, &output(&at("build/classes"))).is_some());
        for model in [
            config(&format!(
                r#"{{"id": ":a", "source_roots": [], "compiler":
                    {{"java_compiler_args": ["-I{}"]}}}}"#,
                at("include")
            )),
            config(
                r#"{"id": ":a", "source_roots": [
                    {"path": "/elsewhere/gen", "kind": "main", "generated": true}]}"#,
            ),
            config(
                r#"{"id": ":a", "source_roots": [
                    {"path": "linked/gen", "kind": "main", "generated": true}]}"#,
            ),
            output(&at("../elsewhere/classes")),
            output(&at("build/../../elsewhere")),
            output(&at("linked/classes")),
            output(&at("dangling")),
            output(&at("blocking/classes")),
        ] {
            assert!(
                template_of_from(&source, root, &roots, &model).is_none(),
                "{:?}",
                model.modules
            );
        }
    }

    #[test]
    fn an_old_feature_level_cannot_materialize_a_template() {
        let root = Path::new("/virtual/root");
        let source = MemoryWorkspaceSource::new(root);
        let roots = Roots::of_from(&source, root).unwrap();
        let mut model: ProjectConfig = serde_json::from_value(serde_json::json!({
            "version": vlie_sync_core::PROJECT_CONFIG_VERSION,
            "model_features": vlie_sync_core::MODEL_FEATURES,
            "modules": [],
            "build_files": {},
        }))
        .unwrap();
        let template = template_of_from(&source, root, &roots, &model).unwrap();
        assert!(materialize_from(&source, root, template, || unreachable!()).is_some());
        model.model_features -= 1;
        let template = template_of_from(&source, root, &roots, &model).unwrap();
        assert!(materialize_from(&source, root, template, || unreachable!()).is_none());
    }

    /// Syncs of sibling worktrees write one entry under their own locks: a
    /// checkout-dependent verdict stays, in whatever order they write.
    #[test]
    fn a_checkout_dependent_verdict_outlives_concurrent_templates() {
        let cache = MemoryTemplateCache::default();
        let entry = Entry::at(Path::new("/virtual/cache"), fingerprint());
        let template = || Template {
            model: serde_json::json!({"version": 3, "modules": []}),
            required: BTreeMap::new(),
            layout: BTreeSet::new(),
        };
        entry
            .write_from(&cache, Some(&template()))
            .expect("the template is kept");
        assert!(entry.read_from(&cache).is_some());
        std::thread::scope(|scope| {
            for writer in 0..8 {
                let (entry, template, cache) = (&entry, &template, &cache);
                scope.spawn(move || {
                    for round in 0..50 {
                        let dependent = writer == 0 && round == 10;
                        let template = (!dependent).then(template);
                        entry
                            .write_from(cache, template.as_ref())
                            .expect("the write succeeds");
                    }
                });
            }
        });
        assert!(entry.read_from(&cache).is_none());
    }

    fn fingerprint() -> vlie_sync_core::fingerprint::BuildFingerprint {
        Inputs {
            version: "fixture",
            tool: BuildTool::Gradle,
            jdk: None,
            kotlin: Vec::new(),
            settings: None,
            sync_settings: None,
            build_files: BTreeMap::new(),
        }
        .fingerprint()
    }

    fn empty_template() -> Template {
        Template {
            model: serde_json::json!({"version": 3, "modules": []}),
            required: BTreeMap::new(),
            layout: BTreeSet::new(),
        }
    }

    #[test]
    fn checkout_dependent_marker_written_during_template_read_wins() {
        let cache = MemoryTemplateCache::default();
        let dir = Path::new("/virtual/cache");
        let fingerprint = fingerprint();
        let model = dir.join(format!("{}.json", fingerprint.to_hex()));
        let marker = dir.join(format!("{}.checkout-dependent", fingerprint.to_hex()));
        let entry = Entry::at(dir, fingerprint);
        entry.write_from(&cache, Some(&empty_template())).unwrap();
        cache.mark_during_read(&model, &marker);
        assert!(entry.read_from(&cache).is_none());
        entry.write_from(&cache, Some(&empty_template())).unwrap();
        assert!(entry.read_from(&cache).is_none());
    }

    #[test]
    fn template_cache_write_errors_and_malformed_files_do_not_publish_a_verdict() {
        let cache = MemoryTemplateCache::default();
        let dir = Path::new("/virtual/cache");
        let fingerprint = fingerprint();
        let model = dir.join(format!("{}.json", fingerprint.to_hex()));
        let marker = dir.join(format!("{}.checkout-dependent", fingerprint.to_hex()));
        let entry = Entry::at(dir, fingerprint);
        cache.file(&model, "malformed json");
        assert!(entry.read_from(&cache).is_none());
        entry.write_from(&cache, Some(&empty_template())).unwrap();
        cache.fail_write(marker, std::io::ErrorKind::PermissionDenied);
        assert_eq!(
            entry.write_from(&cache, None).unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
        assert!(entry.read_from(&cache).is_some());
        cache.fail_write(model, std::io::ErrorKind::PermissionDenied);
        assert!(entry.write_from(&cache, Some(&empty_template())).is_err());
        assert!(entry.read_from(&cache).is_some());
        entry.write_from(&cache, None).unwrap();
        assert!(entry.read_from(&cache).is_none());
    }

    #[test]
    fn disk_and_memory_template_caches_agree_on_marker_precedence() {
        let cache = MemoryTemplateCache::default();
        let disk = tempfile::tempdir().unwrap();
        for (dir, source) in [
            (
                Path::new("/virtual/cache"),
                &cache as &dyn TemplateCacheSource,
            ),
            (disk.path(), &DiskTemplateCache),
        ] {
            let entry = Entry::at(dir, fingerprint());
            assert!(entry.read_from(source).is_none());
            entry.write_from(source, Some(&empty_template())).unwrap();
            assert_eq!(
                entry.read_from(source).unwrap().model,
                empty_template().model
            );
            entry.write_from(source, None).unwrap();
            entry.write_from(source, Some(&empty_template())).unwrap();
            assert!(entry.read_from(source).is_none());
        }
    }

    #[test]
    fn template_materialization_requires_sources_archives_layout_and_current_inputs() {
        let old = Path::new("/virtual/old");
        let new = Path::new("/virtual/new");
        let mut source = MemoryWorkspaceSource::new(old);
        source.file(old.join("app/src/main/java/A.java"), "class A {}");
        source.file(old.join("dependency.jar"), "jar");
        source.file(old.join("pom.xml"), "<project/>");
        let (states, _) = vlie_sync_inputs::hashes::build_files_and_inputs_from(&source, old, None);
        let model: ProjectConfig = serde_json::from_value(serde_json::json!({
            "version": vlie_sync_core::PROJECT_CONFIG_VERSION,
            "model_features": vlie_sync_core::MODEL_FEATURES,
            "synced_at": "2027-01-01T00:00:00Z",
            "working_set": [":app"],
            "build_files": vlie_sync_inputs::hashes::digests(&states),
            "modules": [{"id": ":app", "path": "app", "source_roots": [{"path": "app/src/main/java", "kind": "source", "language": "java"}],
                "compilations": [{"name": "main", "scopes": [], "source_roots": ["app/src/main/java"], "java_output": "/virtual/old/app/classes"}]}],
            "jar_pool": [{"id": "g:dependency:1", "group": "g", "artifact": "dependency", "version": "1", "path": "/virtual/old/dependency.jar", "scope": "compile", "direct": true}]
        })).unwrap();
        let template = || {
            template_of_from(&source, old, &Roots::of_from(&source, old).unwrap(), &model).unwrap()
        };
        let required = template().required;
        assert_eq!(
            required.get("app/src/main/java"),
            Some(&PathKind::Directory)
        );
        assert_eq!(required.get("dependency.jar"), Some(&PathKind::File));
        assert!(!required.contains_key("app/classes"));
        let mut target = MemoryWorkspaceSource::new(new);
        target.file(new.join("pom.xml"), "<project/>");
        target.directory(new.join("app/src/main/java"));
        target.file(new.join("dependency.jar"), "jar");
        assert!(materialize_from(&target, new, template(), || unreachable!()).is_none());
        target.file(new.join("app/src/main/java/B.java"), "class B {}");
        let rebuilt =
            materialize_from(&target, new, template(), || "2027-01-02T00:00:00Z".into()).unwrap();
        assert_eq!(rebuilt.synced_at.as_deref(), Some("2027-01-02T00:00:00Z"));
        assert_eq!(
            rebuilt.jar_pool[0].path,
            new.join("dependency.jar").to_string_lossy()
        );
        assert_eq!(
            rebuilt.modules[0].compilations[0].java_output.as_deref(),
            new.join("app/classes").to_str()
        );
        assert!(rebuilt.working_set.is_empty());
        target.file(
            new.join("pom.xml"),
            "<project><name>changed</name></project>",
        );
        assert!(materialize_from(&target, new, template(), || unreachable!()).is_none());
        target.file(new.join("pom.xml"), "<project/>");
        target.directory(new.join("app/src/test/kotlin"));
        assert!(materialize_from(&target, new, template(), || unreachable!()).is_none());
        let mut missing_archive = MemoryWorkspaceSource::new(new);
        missing_archive.file(new.join("app/src/main/java/B.java"), "class B {}");
        missing_archive.file(new.join("pom.xml"), "<project/>");
        assert!(materialize_from(&missing_archive, new, template(), || unreachable!()).is_none());
    }
}
