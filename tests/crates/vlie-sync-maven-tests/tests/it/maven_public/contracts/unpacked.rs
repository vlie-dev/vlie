// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::io::Write as _;

    use std::path::Path;
    use vlie_sync_core::SyncOptions;
    use vlie_sync_maven::ant::parse_unpacked_archives;
    use vlie_sync_maven::toolchain::LocalRepository;
    use vlie_sync_maven::unpacked::*;

    #[test]
    fn filtered_ant_unzip_materializes_only_selected_entries_and_respects_clean() {
        let dir = tempfile::tempdir().unwrap();
        let repo_dir = dir.path().join("repo");
        let jar_path = repo_dir.join(
            "org/springframework/boot/spring-boot-autoconfigure/3.5.8/\
             spring-boot-autoconfigure-3.5.8.jar",
        );
        std::fs::create_dir_all(jar_path.parent().unwrap()).unwrap();
        {
            let mut zw = zip::ZipWriter::new(std::fs::File::create(&jar_path).unwrap());
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zw.start_file(
                "org/springframework/boot/autoconfigure/data/redis/RedisAutoConfiguration.class",
                opts,
            )
            .unwrap();
            zw.write_all(b"included-redis-class").unwrap();
            zw.start_file(
                "org/springframework/boot/autoconfigure/jdbc/DataSourceAutoConfiguration.class",
                opts,
            )
            .unwrap();
            zw.write_all(b"excluded-jdbc-class").unwrap();
            zw.finish().unwrap();
        }

        let xml = r#"<project>
          <version>4.8.1</version>
          <properties><spring-boot-3.version>3.5.8</spring-boot-3.version></properties>
          <build><plugins>
            <plugin><artifactId>maven-dependency-plugin</artifactId><executions>
              <execution><phase>initialize</phase><goals><goal>copy</goal></goals>
                <configuration><artifactItems>
                  <artifactItem>
                    <groupId>org.springframework.boot</groupId>
                    <artifactId>spring-boot-autoconfigure</artifactId>
                    <version>${spring-boot-3.version}</version>
                    <outputDirectory>/m/target/sb3</outputDirectory>
                  </artifactItem>
                  <artifactItem>
                    <groupId>org.example</groupId>
                    <artifactId>excluded-by-fileset</artifactId>
                    <version>1.0</version>
                    <outputDirectory>/m/target/sb3</outputDirectory>
                  </artifactItem>
                </artifactItems></configuration></execution>
            </executions></plugin>
            <plugin><artifactId>maven-antrun-plugin</artifactId><executions>
              <execution><phase>generate-sources</phase><goals><goal>run</goal></goals>
                <configuration><target>
                  <unzip dest="${project.build.outputDirectory}">
                    <patternset>
                      <include name="**/data/redis/RedisAutoConfiguration.class"/>
                    </patternset>
                    <fileset dir="/m/target/sb3" includes="*.jar"
                      excludes="excluded-by-fileset-*.jar"/>
                  </unzip>
                </target></configuration></execution>
            </executions></plugin>
            <plugin><artifactId>maven-clean-plugin</artifactId><executions>
              <execution><phase>process-classes</phase><goals><goal>clean</goal></goals>
                <configuration><filesets>
                  <fileset>
                    <directory>${project.build.outputDirectory}/org/springframework</directory>
                  </fileset>
                </filesets></configuration></execution>
            </executions></plugin>
          </plugins></build>
        </project>"#;
        let doc = roxmltree::Document::parse(xml).unwrap();
        let project = doc.root_element();
        let build = project
            .children()
            .find(|n| n.has_tag_name("build"))
            .unwrap();
        let unpacked = parse_unpacked_archives(
            project,
            build,
            Path::new("/m/target"),
            Path::new("/m/target/classes"),
        );
        assert_eq!(unpacked.len(), 1);

        let cell = std::cell::OnceCell::new();
        cell.set(vlie_sync_maven::toolchain::RepositoryLocation::Evaluated(
            repo_dir,
        ))
        .unwrap();
        let sync_opts = SyncOptions::new(dir.path().to_path_buf());
        let process = vlie_test_mocks::MockProcessRunner::new();
        let runner = vlie_sync_maven::runner::MavenRunner::new(
            Path::new("mvn"),
            dir.path(),
            &sync_opts,
            &process,
            None,
        );
        let local = LocalRepository {
            runner,
            path: &cell,
        };
        let (compile_jars, test_jars) =
            resolve_unpacked_archives(&unpacked, &local, &dir.path().join(".vlie/unpacked"));
        assert_eq!(compile_jars.len(), 1);
        assert!(test_jars.is_empty());
        let mut filtered =
            zip::ZipArchive::new(std::fs::File::open(&compile_jars[0]).unwrap()).unwrap();
        assert_eq!(filtered.len(), 1);
        assert!(
            filtered
                .by_name(
                    "org/springframework/boot/autoconfigure/data/redis/RedisAutoConfiguration.class"
                )
                .is_ok()
        );
        drop(filtered);

        // A corrupt source entry still opens, but fails its CRC check while
        // being copied. The previously published classpath JAR must survive.
        let previous = std::fs::read(&compile_jars[0]).unwrap();
        let mut corrupt = std::fs::read(&jar_path).unwrap();
        let payload = b"included-redis-class";
        let offset = corrupt
            .windows(payload.len())
            .position(|w| w == payload)
            .unwrap();
        corrupt[offset] ^= 1;
        std::fs::write(&jar_path, corrupt).unwrap();

        let (compile, test) =
            resolve_unpacked_archives(&unpacked, &local, &dir.path().join(".vlie/unpacked"));
        assert!(compile.is_empty());
        assert!(test.is_empty());
        assert_eq!(std::fs::read(&compile_jars[0]).unwrap(), previous);
        assert_eq!(
            std::fs::read_dir(dir.path().join(".vlie/unpacked"))
                .unwrap()
                .count(),
            1
        );
    }
}

#[test]
fn maven_unit_no_unpack_items_leaves_repository_unresolved() {
    use std::{cell::OnceCell, path::Path};
    use vlie_sync_core::{SyncEnvironment, SyncOptions};
    use vlie_sync_maven::{toolchain::LocalRepository, unpacked::resolve_unpacked_archives};
    let root = Path::new("module");
    let options = SyncOptions::new(root.to_path_buf()).with_environment(SyncEnvironment::collect(
        std::iter::empty::<(&str, &str)>(),
        false,
    ));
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
    let (main, test) = resolve_unpacked_archives(&[], &repository, Path::new("unused-cache"));
    assert!(main.is_empty());
    assert!(test.is_empty());
    assert!(cache.get().is_none());
}
