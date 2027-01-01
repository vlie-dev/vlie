// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::collections::{BTreeMap, BTreeSet};
    #[cfg(unix)]
    use std::fs;
    use vlie_sync_core::{BuildTool, ProjectConfig, SyncOptions, fingerprint::Inputs, template::*};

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
        let dir = tempfile::tempdir().expect("a temporary directory");
        let base = dir.path().canonicalize().expect("it resolves");
        let root = base.join("root");
        fs::create_dir_all(root.join("build")).expect("the directory is created");
        fs::create_dir_all(base.join("elsewhere")).expect("the directory is created");
        std::os::unix::fs::symlink(base.join("elsewhere"), root.join("linked"))
            .expect("the link is made");
        std::os::unix::fs::symlink(base.join("nowhere"), root.join("dangling"))
            .expect("the link is made");
        let roots = Roots::of(&root).expect("the root resolves");
        let at = |rel: &str| format!("{}/{rel}", root.display());

        assert!(template_of(&root, &roots, &output(&at("build/classes"))).is_some());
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
        ] {
            assert!(
                template_of(&root, &roots, &model).is_none(),
                "{:?}",
                model.modules
            );
        }
    }

    #[test]
    fn an_old_feature_level_cannot_materialize_a_template() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let roots = Roots::of(root).unwrap();
        let mut model: ProjectConfig = serde_json::from_value(serde_json::json!({
            "version": vlie_sync_core::PROJECT_CONFIG_VERSION,
            "model_features": vlie_sync_core::MODEL_FEATURES,
            "modules": [],
            "build_files": {},
        }))
        .unwrap();
        let template = template_of(root, &roots, &model).unwrap();
        assert!(materialize(root, template).is_some());
        model.model_features -= 1;
        let template = template_of(root, &roots, &model).unwrap();
        assert!(materialize(root, template).is_none());
    }

    /// Syncs of sibling worktrees write one entry under their own locks: a
    /// checkout-dependent verdict stays, in whatever order they write.
    #[test]
    fn a_checkout_dependent_verdict_outlives_concurrent_templates() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let options = SyncOptions::new(dir.path().to_path_buf()).with_cache_root(dir.path().into());
        let fingerprint = Inputs::gather(dir.path(), BuildTool::Gradle, &options)
            .expect("discovery ends")
            .fingerprint();
        let entry = Entry::of(dir.path(), &options, fingerprint);
        let template = || Template {
            model: serde_json::json!({"version": 3, "modules": []}),
            required: BTreeMap::new(),
            layout: BTreeSet::new(),
        };
        entry
            .write(Some(&template()))
            .expect("the template is kept");
        assert!(entry.read().is_some());
        std::thread::scope(|scope| {
            for writer in 0..8 {
                let (entry, template) = (&entry, &template);
                scope.spawn(move || {
                    for round in 0..50 {
                        let dependent = writer == 0 && round == 10;
                        let template = (!dependent).then(template);
                        entry.write(template.as_ref()).expect("the write succeeds");
                    }
                });
            }
        });
        assert!(entry.read().is_none());
    }
}
