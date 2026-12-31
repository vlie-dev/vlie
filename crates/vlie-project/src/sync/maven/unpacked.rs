// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Filtered `.jar` materialization for Maven pre-compile unpacked archives.

use std::path::Path;

use xxhash_rust::xxh3::xxh3_64;

use super::ant::UnpackedArchive;
use super::toolchain::LocalRepository;

/// Resolve unpacked archives for `(compile, test)` classpaths, materializing
/// filtered stored `.jar` archives under `cache_dir` whenever an `<unzip>` /
/// `unpack` filters entries or `process-classes` cleans unpacked directories.
pub(super) fn resolve_unpacked_archives(
    items: &[UnpackedArchive],
    repository: &LocalRepository,
    cache_dir: &Path,
) -> (Vec<String>, Vec<String>) {
    if items.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let repo = repository.path();
    let mut compile_out = Vec::new();
    let mut test_out = Vec::new();
    for item in items {
        let repo_path = item.jar.path_in(repo);
        let source = if repo_path.is_file() {
            repo_path
        } else if let Some(copied) = item.copied_path.as_ref().filter(|p| p.is_file()) {
            copied.clone()
        } else {
            continue;
        };
        let compile_entry = if item.is_unfiltered_for_compile() {
            Some(source.to_string_lossy().into_owned())
        } else {
            materialize_filtered_jar(&source, item, cache_dir, "main", |rel| {
                item.matches_compile(rel)
            })
        };
        let test_entry = if item.cleaned_before_test.is_empty() {
            compile_entry.clone()
        } else {
            materialize_filtered_jar(&source, item, cache_dir, "test", |rel| {
                item.matches_test(rel)
            })
        };
        if let Some(path) = compile_entry
            && !compile_out.contains(&path)
        {
            compile_out.push(path);
        }
        if let Some(path) = test_entry
            && !test_out.contains(&path)
        {
            test_out.push(path);
        }
    }
    (compile_out, test_out)
}

fn materialize_filtered_jar(
    source: &Path,
    item: &UnpackedArchive,
    cache_dir: &Path,
    slot: &str,
    keep: impl Fn(&Path) -> bool,
) -> Option<String> {
    let file = std::fs::File::open(source).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    let mut kept_indices = Vec::new();
    for idx in 0..archive.len() {
        let Ok(entry) = archive.by_index(idx) else {
            continue;
        };
        let Ok(name) = entry.name() else {
            continue;
        };
        if name.ends_with('/') {
            continue;
        }
        let rel = Path::new(name.trim_start_matches('/'));
        if keep(rel) {
            kept_indices.push(idx);
        }
    }
    if kept_indices.is_empty() {
        return None;
    }
    let key = format!(
        "{slot}:{}:{:?}:{:?}",
        source.display(),
        item.filters,
        item.cleaned_before_test
    );
    let digest = xxh3_64(key.as_bytes());
    let safe = |s: &str| {
        s.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect::<String>()
    };
    let file_name = format!(
        "{}__{}__{digest:016x}-{}.jar",
        safe(&item.jar.group),
        safe(&item.jar.artifact),
        safe(&item.jar.version),
    );
    let dest = cache_dir.join(file_name);
    if let Err(err) = vlie_common::fs::write_atomic(&dest, |file| -> zip::result::ZipResult<()> {
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for idx in kept_indices {
            let mut entry = archive.by_index(idx)?;
            let name = entry.name()?.trim_start_matches('/').to_string();
            writer.start_file(name, options)?;
            std::io::copy(&mut entry, &mut writer)?;
        }
        writer.finish()?;
        Ok(())
    }) {
        tracing::warn!(
            source = %source.display(),
            dest = %dest.display(),
            error = %err,
            "failed to materialize filtered Maven archive"
        );
        return None;
    }
    Some(dest.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;
    use crate::sync::SyncOptions;
    use crate::sync::maven::ant::parse_unpacked_archives;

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
        cell.set(super::super::toolchain::RepositoryLocation::Evaluated(
            repo_dir,
        ))
        .unwrap();
        let sync_opts = SyncOptions::new(dir.path().to_path_buf());
        let local = LocalRepository {
            mvn: Path::new("mvn"),
            root: dir.path(),
            options: &sync_opts,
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
