// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_sync_maven::effective::*;
    use vlie_sync_maven::tree::{FullCoordKey, extract_unresolvable_full_coordinates};

    #[test]
    fn artifact_ranges_compare_numeric_components_and_qualifiers() {
        assert!(matches_dependency_version("1.8", "[1.0,2.0)"));
        assert!(matches_dependency_version("2.0", "[2.0.0,3)"));
        assert!(matches_dependency_version("2.0-beta", "[1.0,2.0)"));
        assert!(!matches_dependency_version("2.0-rc1", "[2,3)"));
        assert!(!matches_dependency_version("8", "[1.7,1.9)"));
        assert!(!matches_dependency_version("2.0", "[1.0,2.0)"));
    }

    #[test]
    fn snapshot_versions_require_a_timestamp_and_build_number() {
        let requested = "3.0-rc0-SNAPSHOT";
        assert!(matches_dependency_version(
            "3.0-rc0-20260918.134801-1",
            requested
        ));
        for version in [
            "3.0-rc0-1",
            "3.0-rc0-20260918.134801",
            "3.0-rc0-20260918.134801-1-2",
        ] {
            assert!(!matches_dependency_version(version, requested), "{version}");
        }
    }

    #[test]
    fn unresolvable_coordinate_extraction_retains_version_and_classifier() {
        let maven_output = "\
[INFO] --- dependency:3.6.1:list (default-cli) @ m0 ---
[ERROR] Failed on project m0: Could not resolve dependencies for project vlie.synthetic:m0:jar:0
[ERROR] \tg:a:jar:1 was not found in https://repo.maven.apache.org/maven2
[ERROR] dependency: org.slf4j:slf4j-api:jar:tests:3.0.0-rc0-SNAPSHOT (test)
[ERROR] Failed on project m1: Could not resolve dependencies for project vlie.synthetic:m1:jar:0
[ERROR] Could not find artifact g:b:jar:1
";
        let children = extract_unresolvable_full_coordinates(maven_output);
        let bad = &children[&0];
        assert!(!bad.iter().any(|c| c.artifact == "b"));
        assert!(children[&1].iter().any(|c| c.artifact == "b"));
        assert!(bad.contains(&FullCoordKey {
            kind: "jar".into(),
            group: "g".into(),
            artifact: "a".into(),
            classifier: None,
            version: "1".into(),
        }));
        assert!(!bad.contains(&FullCoordKey {
            kind: "jar".into(),
            group: "g".into(),
            artifact: "a".into(),
            classifier: None,
            version: "2".into(),
        }));
        assert!(bad.contains(&FullCoordKey {
            kind: "jar".into(),
            group: "org.slf4j".into(),
            artifact: "slf4j-api".into(),
            classifier: Some("tests".into()),
            version: "3.0.0-rc0-SNAPSHOT".into(),
        }));
    }
}

#[test]
fn maven_unit_reactor_only_recovery_needs_no_repository_or_process() {
    use rustc_hash::FxHashMap;
    use std::cell::OnceCell;
    use std::path::Path;
    use vlie_sync_core::SyncOptions;
    use vlie_sync_maven::{
        effective::effective_pom_classpaths, pom::parse_reactor, toolchain::LocalRepository,
    };

    let projects = parse_reactor(
        r#"<projects>
      <project><groupId>g</groupId><artifactId>app</artifactId><version>1</version>
        <build><directory>/r/app/target</directory></build>
        <dependencies>
          <dependency><groupId>g</groupId><artifactId>bridge</artifactId><version>1</version><scope>provided</scope></dependency>
          <dependency><groupId>g</groupId><artifactId>leaf</artifactId><version>1</version><scope>compile</scope></dependency>
          <dependency><groupId>g</groupId><artifactId>sys</artifactId><version>1</version><scope>system</scope><systemPath>/sys/library.jar</systemPath></dependency>
        </dependencies></project>
      <project><groupId>g</groupId><artifactId>bridge</artifactId><version>1</version>
        <build><directory>/r/bridge/target</directory></build>
        <dependencies>
          <dependency><groupId>g</groupId><artifactId>leaf</artifactId><version>1</version><scope>runtime</scope></dependency>
          <dependency><groupId>g</groupId><artifactId>optional</artifactId><version>1</version><optional>true</optional></dependency>
          <dependency><groupId>g</groupId><artifactId>testonly</artifactId><version>1</version><scope>test</scope></dependency>
        </dependencies></project>
      <project><groupId>g</groupId><artifactId>leaf</artifactId><version>1</version>
        <build><directory>/r/leaf/target</directory></build></project>
    </projects>"#,
    );
    let root = Path::new("/r");
    let options = SyncOptions::new(root.to_path_buf());
    let cache = OnceCell::new();
    let process = vlie_test_mocks::MockProcessRunner::new();
    let runner = vlie_sync_maven::runner::MavenRunner::new(
        Path::new("unused-maven"),
        root,
        &options,
        &process,
        None,
    );
    let repository = LocalRepository {
        runner,
        path: &cache,
    };
    let source = vlie_test_mocks::MemoryWorkspaceSource::new(root);
    let results = effective_pom_classpaths(
        root,
        &projects,
        &[0, 2],
        &FxHashMap::default(),
        &repository,
        &source,
    )
    .unwrap();
    assert!(cache.get().is_none());
    assert_eq!(results.len(), 2);
    assert!(
        results
            .iter()
            .all(|result| result.proven && result.unresolved.is_empty())
    );
    let entries = results[0].entries.as_ref().unwrap();
    let observed: Vec<_> = entries
        .iter()
        .map(|(scope, file)| (scope.as_str(), Path::new(file)))
        .collect();
    assert_eq!(
        observed,
        [
            ("provided", Path::new("/r/bridge/target/classes")),
            ("compile", Path::new("/r/leaf/target/classes")),
            ("system", Path::new("/sys/library.jar")),
        ]
    );
    assert!(results[1].entries.as_ref().unwrap().is_empty());
}

#[test]
fn maven_unit_fallback_reactor_does_not_consume_stale_reports() {
    use rustc_hash::FxHashMap;
    use std::{cell::OnceCell, fs, path::Path};
    use vlie_core::ProcessOutput;
    use vlie_sync_core::{SyncEnvironment, SyncError, SyncOptions};
    use vlie_sync_maven::{
        effective::effective_pom_classpaths,
        pom::parse_reactor,
        runner::MavenRunner,
        toolchain::{LocalRepository, RepositoryLocation},
    };
    use vlie_test_mocks::{MemoryWorkspaceSource, MockProcessRunner};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let fallback = root.join(".vlie/fallback-reactor");
    let repo = root.join("repository");
    let xml = format!(
        "<project><groupId>g</groupId><artifactId>app</artifactId><version>1</version>\
         <build><directory>{}/target</directory></build>\
         <dependencies><dependency><groupId>g</groupId><artifactId>lib</artifactId>\
         <version>1</version></dependency></dependencies></project>",
        root.display()
    );
    let reactor = parse_reactor(&xml);
    let options = SyncOptions::new(root.to_path_buf()).with_environment(SyncEnvironment::collect(
        std::iter::empty::<(&str, &str)>(),
        false,
    ));
    let process = MockProcessRunner::new();
    let program = Path::new("mock-maven");
    process.script_with(program, |request| {
        let report = request
            .current_dir
            .as_ref()
            .unwrap()
            .join(".vlie/fallback-reactor/m0/deps.txt");
        assert!(!report.exists());
        Ok(ProcessOutput {
            success: true,
            code: Some(0),
            stdout: Vec::new(),
            stderr: Vec::new(),
        })
    });
    let cache = OnceCell::from(RepositoryLocation::Evaluated(repo.clone()));
    let runner = MavenRunner::new(program, root, &options, &process, None);
    let local = LocalRepository {
        runner,
        path: &cache,
    };
    let source = MemoryWorkspaceSource::new(root);
    let recover =
        || effective_pom_classpaths(root, &reactor, &[0], &FxHashMap::default(), &local, &source);

    fs::create_dir(fallback.parent().unwrap()).unwrap();
    fs::write(&fallback, "not a directory").unwrap();
    assert!(matches!(recover(), Err(SyncError::IoError(_))));
    assert!(process.recorded_requests().is_empty());

    fs::remove_file(&fallback).unwrap();
    fs::create_dir_all(fallback.join("m0")).unwrap();
    fs::write(
        fallback.join("m0/deps.txt"),
        "g:lib:jar:1:compile:/stale/lib-1.jar",
    )
    .unwrap();
    let results = recover().unwrap();
    assert_eq!(process.recorded_requests().len(), 1);
    assert!(!results[0].proven);
    let entries = results[0].entries.as_ref().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(Path::new(&entries[0].1), repo.join("g/lib/1/lib-1.jar"));
    assert!(!fallback.exists());
}

#[test]
fn maven_runner_unit_snapshot_fallback_selects_latest_regular_archive() {
    use rustc_hash::FxHashMap;
    use std::{cell::OnceCell, io::ErrorKind, path::Path};
    use vlie_sync_core::{SyncEnvironment, SyncOptions};
    use vlie_sync_maven::{
        effective::effective_pom_classpaths,
        pom::parse_reactor,
        runner::MavenRunner,
        toolchain::{LocalRepository, RepositoryLocation},
    };
    use vlie_test_mocks::MockProcessRunner;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let repo = root.join("repository");
    let artifacts = repo.join("g/lib/1-SNAPSHOT");
    let mut source = vlie_test_mocks::MemoryWorkspaceSource::new(root);
    for suffix in ["", "-tests"] {
        for stamp in [
            "20270101.000000-9",
            "20270101.000000-10",
            "20261231.235959-999",
        ] {
            source.file(
                artifacts.join(format!("lib-1-{stamp}{suffix}.jar")),
                "archive",
            );
        }
        source.directory(artifacts.join(format!("lib-1-20270102.000000-1{suffix}.jar")));
    }
    let xml = format!(
        "<project><groupId>g</groupId><artifactId>app</artifactId><version>1</version><build><directory>{}/target</directory></build><dependencies><dependency><groupId>g</groupId><artifactId>lib</artifactId><version>1-SNAPSHOT</version></dependency><dependency><groupId>g</groupId><artifactId>lib</artifactId><version>1-SNAPSHOT</version><type>test-jar</type><scope>test</scope></dependency></dependencies></project>",
        root.display()
    );
    let reactor = parse_reactor(&xml);
    let options = SyncOptions::new(root.to_path_buf()).with_environment(SyncEnvironment::collect(
        std::iter::empty::<(&str, &str)>(),
        false,
    ));
    let process = MockProcessRunner::new();
    let program = Path::new("missing-maven");
    process.script_err(program, ErrorKind::NotFound, "not available");
    let cache = OnceCell::from(RepositoryLocation::Evaluated(repo));
    let runner = MavenRunner::new(program, root, &options, &process, None);
    let local = LocalRepository {
        runner,
        path: &cache,
    };
    let recover = |source: &vlie_test_mocks::MemoryWorkspaceSource| {
        effective_pom_classpaths(root, &reactor, &[0], &FxHashMap::default(), &local, source)
            .unwrap()
    };
    let result = recover(&source);
    let entries = result[0].entries.as_ref().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(
        Path::new(&entries[0].1),
        artifacts.join("lib-1-20270101.000000-10.jar")
    );
    assert_eq!(
        Path::new(&entries[1].1),
        artifacts.join("lib-1-20270101.000000-10-tests.jar")
    );
    assert!(!result[0].proven);
    assert!(result[0].unresolved.is_empty());
    source.file(artifacts.join("lib-1-SNAPSHOT.jar"), "archive");
    let result = recover(&source);
    assert_eq!(
        Path::new(&result[0].entries.as_ref().unwrap()[0].1),
        artifacts.join("lib-1-SNAPSHOT.jar")
    );
}

#[test]
fn maven_unit_resolver_reports_require_matching_artifact_extension() {
    use rustc_hash::FxHashMap;
    use std::{cell::OnceCell, path::Path};
    use vlie_core::ProcessOutput;
    use vlie_sync_core::{SyncEnvironment, SyncOptions};
    use vlie_sync_maven::{
        effective::effective_pom_classpaths,
        pom::parse_reactor,
        runner::MavenRunner,
        toolchain::{LocalRepository, RepositoryLocation},
    };
    use vlie_test_mocks::{MemoryWorkspaceSource, MockProcessRunner};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let repo = root.join("repository");
    let xml = format!(
        "<project><groupId>g</groupId><artifactId>app</artifactId><version>1</version><build><directory>{}/target</directory></build><dependencies><dependency><groupId>g</groupId><artifactId>lib</artifactId><version>1</version></dependency></dependencies></project>",
        root.display()
    );
    let reactor = parse_reactor(&xml);
    let options = SyncOptions::new(root.to_path_buf()).with_environment(SyncEnvironment::collect(
        std::iter::empty::<(&str, &str)>(),
        false,
    ));
    let process = MockProcessRunner::new();
    let program = Path::new("mock-maven");
    process.script_with(program, |request| {
        let cwd = request.current_dir.as_ref().unwrap();
        std::fs::write(
            cwd.join(".vlie/fallback-reactor/m0/deps.txt"),
            "g:lib:pom:1:compile:/repo/lib-1.pom",
        )?;
        Ok(ProcessOutput {
            success: true,
            code: Some(0),
            stdout: Vec::new(),
            stderr: Vec::new(),
        })
    });
    let candidate = repo.join("g/lib/1/lib-1.jar");
    let mut source = MemoryWorkspaceSource::new(root);
    source.file(&candidate, "archive");
    let cache = OnceCell::from(RepositoryLocation::Evaluated(repo));
    let runner = MavenRunner::new(program, root, &options, &process, None);
    let local = LocalRepository {
        runner,
        path: &cache,
    };
    let result =
        effective_pom_classpaths(root, &reactor, &[0], &FxHashMap::default(), &local, &source)
            .unwrap();
    assert!(!result[0].proven);
    assert!(result[0].unresolved.is_empty());
    assert_eq!(
        result[0].entries.as_ref().unwrap(),
        &[("compile".into(), candidate.to_string_lossy().into_owned())]
    );
}

#[test]
fn maven_unit_reactor_dependency_exclusions_follow_each_resolution_path() {
    use rustc_hash::FxHashMap;
    use std::{cell::OnceCell, path::Path};
    use vlie_core::ProcessOutput;
    use vlie_sync_core::{SyncEnvironment, SyncOptions};
    use vlie_sync_maven::{
        effective::effective_pom_classpaths,
        pom::parse_reactor,
        runner::MavenRunner,
        toolchain::{LocalRepository, RepositoryLocation},
    };
    use vlie_test_mocks::{MemoryWorkspaceSource, MockProcessRunner};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let module = |name, dependencies| {
        format!(
            "<project><groupId>g</groupId><artifactId>{name}</artifactId><version>1</version><build><directory>{}/{name}/target</directory></build><dependencies>{dependencies}</dependencies></project>",
            root.display()
        )
    };
    let dep = |artifact, exclusions| {
        format!(
            "<dependency><groupId>g</groupId><artifactId>{artifact}</artifactId><version>1</version>{exclusions}</dependency>"
        )
    };
    let exclusions = "<exclusions><exclusion><groupId>g</groupId><artifactId>excluded</artifactId></exclusion><exclusion><groupId>skip</groupId><artifactId>*</artifactId></exclusion></exclusions>";
    let mixed = dep("bridge", exclusions) + &dep("alternate", "");
    let bridge = dep("excluded", "")
        + &dep("external", "")
        + "<dependency><groupId>skip</groupId><artifactId>artifact</artifactId><version>1</version></dependency>";
    let xml = format!(
        "<projects>{}{}{}{}{}{}</projects>",
        module("limited", dep("bridge", exclusions)),
        module("open", dep("bridge", "")),
        module("mixed", mixed),
        module("bridge", bridge),
        module("alternate", dep("bridge", "")),
        module("excluded", String::new()),
    );
    let reactor = parse_reactor(&xml);
    let options = SyncOptions::new(root.to_path_buf()).with_environment(SyncEnvironment::collect(
        std::iter::empty::<(&str, &str)>(),
        false,
    ));
    let process = MockProcessRunner::new();
    let program = Path::new("mock-maven");
    process.script_with(program, |request| {
        let cwd = request.current_dir.as_ref().unwrap();
        let fallback = cwd.join(".vlie/fallback-reactor");
        let mut external_children = 0;
        for entry in std::fs::read_dir(fallback)? {
            let path = entry?.path();
            if !path.is_dir() {
                continue;
            }
            let xml = std::fs::read_to_string(path.join("pom.xml"))?;
            let report = if xml.contains("<artifactId>external</artifactId>") {
                external_children += 1;
                if xml.contains("<exclusions>") {
                    assert!(xml.contains("<artifactId>excluded</artifactId>"));
                    assert!(xml.contains("<groupId>skip</groupId>"));
                    "g:external:jar:1:compile:/repo/external.jar"
                } else {
                    "g:external:jar:1:compile:/repo/external.jar\ng:excluded:jar:1:compile:/repo/excluded.jar"
                }
            } else {
                assert!(xml.contains("<artifactId>artifact</artifactId>"));
                "skip:artifact:jar:1:compile:/repo/skipped.jar"
            };
            std::fs::write(path.join("deps.txt"), report)?;
        }
        // One resolved external coordinate has different exclusion sets.
        assert_eq!(external_children, 2);
        Ok(ProcessOutput { success: true, code: Some(0), stdout: Vec::new(), stderr: Vec::new() })
    });
    let cache = OnceCell::from(RepositoryLocation::Evaluated(root.join("repository")));
    let runner = MavenRunner::new(program, root, &options, &process, None);
    let local = LocalRepository {
        runner,
        path: &cache,
    };
    let source = MemoryWorkspaceSource::new(root);
    let models = effective_pom_classpaths(
        root,
        &reactor,
        &[0, 1, 2],
        &FxHashMap::default(),
        &local,
        &source,
    )
    .unwrap();
    assert!(
        models
            .iter()
            .all(|model| model.proven && model.unresolved.is_empty())
    );
    let limited = models[0].entries.as_ref().unwrap();
    assert_eq!(limited.len(), 2);
    assert!(
        limited
            .iter()
            .any(|(_, path)| Path::new(path) == root.join("bridge/target/classes"))
    );
    assert!(limited.iter().any(|(_, path)| path == "/repo/external.jar"));
    for model in &models[1..] {
        let entries = model.entries.as_ref().unwrap();
        assert!(
            entries
                .iter()
                .any(|(_, path)| Path::new(path) == root.join("excluded/target/classes"))
        );
        assert!(entries.iter().any(|(_, path)| path == "/repo/excluded.jar"));
        assert!(entries.iter().any(|(_, path)| path == "/repo/skipped.jar"));
        assert_eq!(
            entries
                .iter()
                .filter(|(_, path)| path == "/repo/external.jar")
                .count(),
            1
        );
    }
    assert_eq!(process.recorded_requests().len(), 1);
}
