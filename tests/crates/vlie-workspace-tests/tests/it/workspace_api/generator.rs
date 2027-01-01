// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::VlieDatabase;

use vlie_salsa::Db;
use vlie_vfs::Vfs;
use vlie_workspace::bootstrap_workspace;

/// REQ-1113, REQ-8721: recovering dependency lists after a reactor failure
/// must preserve the distinction between available and missing generator outputs.
#[cfg(unix)]
#[test]
fn maven_fallback_preserves_compilation_specific_generator_availability() {
    use std::fmt::Write;

    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |rel: &str, content: &str| {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    };
    write(
        "pom.xml",
        "<project><modules><module>complete</module><module>blocker</module>\
         <module>proto</module><module>kapt</module></modules></project>",
    );
    let protobuf = r#"<plugin><groupId>org.xolstice.maven.plugins</groupId>
        <artifactId>protobuf-maven-plugin</artifactId><executions><execution>
        <goals><goal>compile</goal><goal>compile-custom</goal></goals>
        <configuration><pluginId>grpc-java</pluginId></configuration>
        </execution></executions></plugin>"#;
    let kapt = r#"<plugin><groupId>org.jetbrains.kotlin</groupId>
        <artifactId>kotlin-maven-plugin</artifactId><executions><execution>
        <id>test-kapt</id><goals><goal>test-kapt</goal></goals><configuration>
        <annotationProcessorPaths><annotationProcessorPath><groupId>g</groupId>
        <artifactId>processor</artifactId><version>1</version></annotationProcessorPath>
        </annotationProcessorPaths></configuration></execution><execution>
        <id>test-compile</id><goals><goal>test-compile</goal></goals>
        </execution></executions></plugin>"#;
    let mut pom = String::from("<projects>");
    for (name, generator) in [
        ("complete", protobuf),
        ("blocker", ""),
        ("proto", protobuf),
        ("kapt", kapt),
    ] {
        let dir = root.join(name);
        write!(
            pom,
            "<project><groupId>g</groupId><artifactId>{name}</artifactId><version>1</version>
             <build><directory>{dir}/target</directory>
             <sourceDirectory>{dir}/src/main/java</sourceDirectory>
             <testSourceDirectory>{dir}/src/test/kotlin</testSourceDirectory>
             <plugins><plugin><artifactId>maven-compiler-plugin</artifactId><executions>
             <execution><id>default-compile</id><goals><goal>compile</goal></goals></execution>
             <execution><id>default-testCompile</id><goals><goal>testCompile</goal></goals>
             </execution></executions></plugin>{generator}</plugins></build>
             <dependencies><dependency><groupId>g</groupId><artifactId>lib</artifactId>
             <version>1</version></dependency></dependencies></project>",
            dir = dir.display(),
        )
        .unwrap();
        write(&format!("{name}/pom.xml"), "<project/>");
    }
    pom.push_str("</projects>");
    write("effective-pom.fixture", &pom);
    for name in ["complete", "proto"] {
        write(
            &format!("{name}/src/main/proto/message.proto"),
            "syntax = \"proto3\"; message Message {}",
        );
    }
    write("blocker/src/main/java/Blocker.java", "class Blocker {}");
    write(
        "complete/src/main/java/Complete.java",
        "import missing.Ghost; class Complete { Ghost field; }",
    );
    write(
        "proto/src/main/java/Proto.java",
        "import generated.Message; class Proto { Message field; }",
    );
    write(
        "proto/src/test/kotlin/ProtoTest.java",
        "import generated.ServiceGrpc; class ProtoTest { ServiceGrpc field; }",
    );
    write(
        "kapt/src/main/java/Main.java",
        "import missing.Ghost; class Main { Ghost field; }",
    );
    write(
        "kapt/src/test/kotlin/Kapt.kt",
        "import generated.Controller_\nclass Kapt(val controller: Controller_)\n",
    );
    let jar = root.join("lib-1.jar");
    zip::ZipWriter::new(std::fs::File::create(&jar).unwrap())
        .finish()
        .unwrap();
    vlie_test_support::write_executable(
        root.join("mvnw"),
        r#"#!/bin/sh
case "$*" in
  *fallback-reactor*)
    echo fallback > fallback-ran
    for d in .vlie/fallback-reactor/m*; do
      echo "g:lib:jar:1:compile:$PWD/lib-1.jar" > "$d/deps.txt"
    done;;
  *help:effective-pom*)
    cp effective-pom.fixture .vlie/effective-pom.xml
    mkdir -p complete/.vlie complete/target/generated-sources/protobuf/java/generated
    echo 'package generated; public class Message {}' \
      > complete/target/generated-sources/protobuf/java/generated/Message.java
    mkdir -p complete/target/generated-sources/protobuf/grpc-java/generated
    echo 'package generated; public class ServiceGrpc {}' \
      > complete/target/generated-sources/protobuf/grpc-java/generated/ServiceGrpc.java
    echo "g:lib:jar:1:compile:$PWD/lib-1.jar" > complete/.vlie/dependencies.txt
    echo '[ERROR] Failed to execute goal on project blocker: Kotlin compilation failed'
    exit 1;;
esac
"#,
    )
    .unwrap();
    let options = vlie_sync_core::SyncOptions::new(root.clone())
        .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted)
        .offline();
    vlie_sync_dispatch::sync_maven(&root, &options).unwrap();
    assert!(root.join("fallback-ran").is_file());
    let model = vlie_project_model::load_project_config(&root)
        .unwrap()
        .unwrap();
    let compilation = |module: &str, name: &str| {
        model
            .modules
            .iter()
            .find(|m| m.id == module)
            .unwrap()
            .compilations
            .iter()
            .find(|c| c.name == name)
            .unwrap()
    };
    let complete = compilation(":complete", "main");
    for output in [
        "complete/target/generated-sources/protobuf/java/generated/Message.java",
        "complete/target/generated-sources/protobuf/grpc-java/generated/ServiceGrpc.java",
    ] {
        assert!(
            complete
                .source_roots
                .iter()
                .any(|path| root.join(output).starts_with(root.join(path))),
            "successful generator output {output} must remain in the model"
        );
    }
    assert!(!complete.generated_sources_incomplete);
    assert!(!compilation(":kapt", "main").generated_sources_incomplete);
    assert!(!compilation(":proto", "main").classpath_incomplete);
    assert!(!compilation(":kapt", "test").classpath_incomplete);
    assert!(!compilation(":proto", "test").generated_sources_incomplete);
    assert!(
        model
            .incomplete_compilations()
            .contains(&(":proto".into(), "test".into()))
    );
    assert!(
        !model
            .incomplete_compilations()
            .contains(&(":complete".into(), "main".into()))
    );
    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    bootstrap_workspace(&mut db, &mut vfs, &root);
    db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    let codes = |suffix: &str| {
        let id = db
            .workspace()
            .unwrap()
            .files(&db)
            .iter()
            .copied()
            .find(|&id| vfs.file_path(id).ends_with(suffix))
            .unwrap();
        let source = db.lookup_file(id).unwrap();
        vlie_analysis::all_diagnostics(&db, source)
            .iter()
            .map(|d| d.kind.code())
            .collect::<Vec<_>>()
    };
    assert!(codes("Complete.java").contains(&"J03001"));
    assert!(codes("Main.java").contains(&"J03001"));
    let actual = (
        compilation(":proto", "main").generated_sources_incomplete,
        compilation(":kapt", "test").generated_sources_incomplete,
        codes("Proto.java").contains(&"J03001"),
        codes("Kapt.kt").contains(&"K03001"),
    );
    assert_eq!(
        actual,
        (true, true, false, false),
        "missing protobuf and test-kapt outputs must mark their compilations incomplete \
         and suppress unresolved imports"
    );
    assert!(
        !codes("ProtoTest.java").contains(&"J03001"),
        "the test compilation must inherit missing main generator declarations"
    );
}
