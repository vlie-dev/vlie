// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven toolchain, host JDK, and local repository lookup helpers.

use std::path::{Path, PathBuf};
use std::process::Command;
use vlie_sync_core::environment::SyncEnvironment;
use vlie_sync_core::options::{BuildTool, SyncError};

use super::maven_run;
use vlie_sync_core::SyncOptions;
use vlie_sync_core::config::DependencyConfig;
use vlie_sync_core::jdk::same_directory;

/// A jar a POM names by its coordinates, whose file sits in the local
/// repository at a path they decide: an unpacked artifact or an
/// `<annotationProcessorPaths>` entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct JarArtifact {
    pub(super) group: String,
    pub(super) artifact: String,
    pub(super) version: String,
    pub(super) classifier: Option<String>,
}

impl JarArtifact {
    /// Where the local repository `repository` keeps it:
    /// `<group as dirs>/<artifact>/<version>/<artifact>-<version>[-<classifier>].jar`.
    pub(super) fn path_in(&self, repository: &Path) -> PathBuf {
        let mut path = repository.to_path_buf();
        path.extend(self.group.split('.'));
        path.push(&self.artifact);
        path.push(&self.version);
        path.push(match &self.classifier {
            Some(c) => format!("{}-{}-{c}.jar", self.artifact, self.version),
            None => format!("{}-{}.jar", self.artifact, self.version),
        });
        path
    }
}

/// The JDK version requirement each of a module's `main` and `test`
/// compilations takes its javac from: the `jdkToolchain` of
/// `maven-compiler-plugin`'s `default-compile` or `default-testCompile`
/// execution, else of the plugin's own configuration, else the `jdk`
/// toolchain `maven-toolchains-plugin` selects (REQ-9985).
pub(super) fn toolchain_requirements(build: roxmltree::Node) -> [Option<String>; 2] {
    let plugins: Vec<roxmltree::Node> = build
        .children()
        .filter(|n| n.has_tag_name("plugins"))
        .flat_map(|p| p.children())
        .filter(|n| n.has_tag_name("plugin"))
        .collect();
    let artifact = |plugin: &roxmltree::Node| {
        plugin
            .children()
            .find(|n| n.has_tag_name("artifactId"))
            .and_then(|n| n.text())
            .map(str::trim)
            .map(str::to_string)
    };
    let version_in = |node: roxmltree::Node, holder: &str| -> Option<String> {
        node.children()
            .find(|n| n.has_tag_name(holder))?
            .children()
            .find(|n| n.has_tag_name("version"))?
            .text()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
    };
    fn configuration<'a, 'i>(node: roxmltree::Node<'a, 'i>) -> Option<roxmltree::Node<'a, 'i>> {
        node.children().find(|n| n.has_tag_name("configuration"))
    }
    let selected = plugins
        .iter()
        .filter(|p| artifact(p).as_deref() == Some("maven-toolchains-plugin"))
        .flat_map(|p| p.descendants())
        .filter(|n| n.has_tag_name("toolchains"))
        .find_map(|n| version_in(n, "jdk"));
    let compiler = plugins
        .iter()
        .find(|p| artifact(p).as_deref() == Some("maven-compiler-plugin"));
    let plugin_level = compiler
        .and_then(|p| configuration(*p))
        .and_then(|c| version_in(c, "jdkToolchain"));
    let execution = |id: &str| {
        compiler?
            .children()
            .filter(|n| n.has_tag_name("executions"))
            .flat_map(|e| e.children())
            .filter(|e| e.has_tag_name("execution"))
            .find(|e| {
                e.children()
                    .find(|n| n.has_tag_name("id"))
                    .and_then(|n| n.text())
                    .is_some_and(|t| t.trim() == id)
            })
            .and_then(configuration)
            .and_then(|c| version_in(c, "jdkToolchain"))
    };
    ["default-compile", "default-testCompile"].map(|id| {
        execution(id)
            .or_else(|| plugin_level.clone())
            .or_else(|| selected.clone())
    })
}

/// The JDKs `~/.m2/toolchains.xml` declares, in its order, each with the
/// version it provides and its home.
#[derive(Default)]
pub(super) struct Toolchains(Vec<(String, String)>);

impl Toolchains {
    /// The user's toolchains file, or none when it can't be read.
    pub(super) fn read(environment: &SyncEnvironment) -> Self {
        let Some(home) = environment.home() else {
            return Self::default();
        };
        let path = home.join(".m2/toolchains.xml");
        std::fs::read_to_string(path)
            .map(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    pub(super) fn parse(xml: &str) -> Self {
        let Ok(doc) = roxmltree::Document::parse(xml) else {
            return Self::default();
        };
        let text = |node: roxmltree::Node, path: &[&str]| -> Option<String> {
            let mut at = node;
            for name in path {
                at = at.children().find(|n| n.has_tag_name(*name))?;
            }
            at.text().map(|t| t.trim().to_string())
        };
        Self(
            doc.root_element()
                .children()
                .filter(|n| n.has_tag_name("toolchain"))
                .filter(|n| text(*n, &["type"]).as_deref() == Some("jdk"))
                .filter_map(|n| {
                    Some((
                        text(n, &["provides", "version"])?,
                        text(n, &["configuration", "jdkHome"])?,
                    ))
                })
                .collect(),
        )
    }

    /// The home of the first JDK whose version meets `requirement`, as
    /// Maven's toolchain manager matches a version.
    pub(super) fn home(&self, requirement: &str) -> Option<String> {
        self.0
            .iter()
            .find(|(version, _)| version_meets(version, requirement))
            .map(|(_, home)| home.clone())
    }
}

/// Whether the JDK version `version` meets the toolchain requirement
/// `requirement`: a Maven version range contains it, or a plain version
/// matches its normalized components (treating trailing zeros as equal, as
/// Maven's `VersionMatcher` does).
fn version_meets(version: &str, requirement: &str) -> bool {
    super::version::meets(version, requirement, |v| {
        let mut parts: Vec<u32> = v
            .strip_prefix("1.")
            .unwrap_or(v)
            .split(['.', '-', '+', '_'])
            .map_while(|part| part.parse().ok())
            .collect();
        while parts.last() == Some(&0) && parts.len() > 1 {
            parts.pop();
        }
        parts
    })
}

/// The local repository Maven resolves into, asked of Maven once per sync
/// and only when a step needs it.
pub(super) struct LocalRepository<'a> {
    pub(super) mvn: &'a Path,
    pub(super) root: &'a Path,
    pub(super) options: &'a SyncOptions,
    pub(super) path: &'a std::cell::OnceCell<RepositoryLocation>,
}

/// A repository directory, retaining whether Maven confirmed its location.
#[derive(Debug)]
pub(super) enum RepositoryLocation {
    Evaluated(PathBuf),
    Default(PathBuf),
}

impl RepositoryLocation {
    fn from_evaluation(path: Option<PathBuf>, options: &SyncOptions) -> Self {
        match path {
            Some(path) => Self::Evaluated(path),
            None => Self::Default(default_repository(options)),
        }
    }

    fn path(&self) -> &Path {
        match self {
            Self::Evaluated(path) | Self::Default(path) => path,
        }
    }
}

impl LocalRepository<'_> {
    /// Ask for the repository in the same process as the recovery goals.
    /// The help plugin writes to output, independently of dependency:list,
    /// which uses outputFile.
    pub(super) fn recover(
        &self,
        mut args: Vec<String>,
    ) -> Result<std::process::Output, vlie_sync_core::SyncError> {
        let path = self.root.join(".vlie/local-repository.txt");
        std::fs::remove_file(&path).ok();
        args.extend([
            "help:evaluate".into(),
            "-Dexpression=settings.localRepository".into(),
            format!("-Doutput={}", path.display()),
        ]);
        let output = maven_run(&mut Command::new(self.mvn), &args, self.root, self.options);
        self.path.get_or_init(|| {
            RepositoryLocation::from_evaluation(
                std::fs::read_to_string(&path)
                    .ok()
                    .and_then(|text| evaluated_local_repository(&text)),
                self.options,
            )
        });
        std::fs::remove_file(path).ok();
        output
    }

    /// The repository's directory, as [`local_repository`] finds it.
    pub(super) fn path(&self) -> &Path {
        self.path
            .get_or_init(|| {
                local_repository(self.mvn, self.root, self.options)
                    .unwrap_or_else(|_| RepositoryLocation::from_evaluation(None, self.options))
            })
            .path()
    }

    /// The confirmed repository root, if Maven has reported one.
    pub(super) fn evaluated_path(&self) -> Option<&Path> {
        match self.path.get()? {
            RepositoryLocation::Evaluated(path) => Some(path),
            RepositoryLocation::Default(_) => None,
        }
    }

    /// Find the repository now, so that an error that ends the sync (a
    /// timeout, a cancel, no JVM) stops it, as [`Self::path`] can't.
    ///
    /// # Errors
    ///
    /// An error that [`SyncError::ends_sync`], from the run that asks Maven.
    pub(super) fn ensure(&self) -> Result<&Path, SyncError> {
        if let Some(path) = self.path.get() {
            return Ok(path.path());
        }
        let found = local_repository(self.mvn, self.root, self.options)?;
        Ok(self.path.get_or_init(|| found).path())
    }
}

/// The local repository Maven resolves into: `settings.localRepository`,
/// else `~/.m2/repository`.
fn local_repository(
    mvn: &Path,
    root: &Path,
    options: &SyncOptions,
) -> Result<RepositoryLocation, SyncError> {
    let args = [
        "help:evaluate".to_string(),
        "-N".to_string(),
        "-Dexpression=settings.localRepository".to_string(),
        "-q".to_string(),
        "-DforceStdout".to_string(),
        super::NO_BUILD_CACHE.to_string(),
    ];
    let output = super::best_effort(maven_run(&mut Command::new(mvn), &args, root, options))?;
    Ok(RepositoryLocation::from_evaluation(
        output
            .filter(|o| o.status.success())
            .and_then(|o| evaluated_local_repository(&String::from_utf8_lossy(&o.stdout))),
        options,
    ))
}

fn default_repository(options: &SyncOptions) -> PathBuf {
    let home = options.sync_environment().home();
    home.unwrap_or_default().join(".m2/repository")
}

/// The path `help:evaluate -DforceStdout` printed: its first line, when that
/// is an absolute path.
pub(super) fn evaluated_local_repository(stdout: &str) -> Option<PathBuf> {
    let first = stdout.lines().map(str::trim).find(|l| !l.is_empty())?;
    Path::new(first).is_absolute().then(|| PathBuf::from(first))
}

/// The JDK Maven runs on, which compiles every module whose toolchain picks
/// no other, found for each build root the sync extracts.
pub(super) struct HostJdk {
    pub(super) home: Option<PathBuf>,
    pub(super) feature: Option<u32>,
}

impl HostJdk {
    pub(super) fn find(root: &Path, options: &SyncOptions) -> Result<Self, SyncError> {
        let home = vlie_sync_core::jdk::find(root, BuildTool::Maven, options)?.ok();
        let feature = home.as_deref().and_then(vlie_runtime::jdk_feature_version);
        Ok(Self { home, feature })
    }

    /// Whether a compile whose toolchain requirement is `spec` runs another
    /// javac than the host's.
    pub(super) fn differs_for(&self, spec: &str, toolchains: &Toolchains) -> bool {
        match toolchains.home(spec) {
            Some(home) => self
                .home
                .as_deref()
                .is_none_or(|host| !same_directory(host, Path::new(&home))),
            None => self
                .feature
                .is_none_or(|feature| !version_meets(&feature.to_string(), spec)),
        }
    }

    /// Prefer the host when it supports the requested level. Only source
    /// compatibility can use a compiler predating the --release option.
    pub(super) fn compatible_toolchain(
        &self,
        release: Option<u8>,
        source: Option<u8>,
        toolchains: &Toolchains,
    ) -> Option<String> {
        let host = self.feature?;
        let needed = release.or(source)?;
        if u32::from(needed) > host {
            return toolchains.home(&format!("[{needed},)"));
        }
        let range = match (release, needed, host) {
            (None, ..=5, 9..) => "[5,9)",
            (None, 6, 12..) => "[6,12)",
            (None, 7, 20..) => "[7,20)",
            _ => return None,
        };
        toolchains.home(range)
    }
}

fn parse_jar_gav(filename: &str) -> Option<(String, String)> {
    let name = filename.strip_suffix(".jar")?;
    let parts: Vec<&str> = name.split('-').collect();
    if parts.len() >= 2 {
        Some((parts[0].to_string(), parts[1].to_string()))
    } else {
        None
    }
}

/// Derive coordinates from the path relative to Maven's confirmed local
/// repository. Without a confirmed root, recognize the conventional
/// `repository` path component.
pub(super) fn derive_gav_from_repository_path(
    path: &Path,
    repository: Option<&Path>,
) -> Option<(String, String, String)> {
    let relative;
    let components: Vec<&str> = if let Some(repository) = repository {
        relative = match path.strip_prefix(repository) {
            Ok(path) => path.to_path_buf(),
            Err(_) => vlie_sync_inputs::build_inputs::resolved(path)
                .strip_prefix(vlie_sync_inputs::build_inputs::resolved(repository))
                .ok()?
                .to_path_buf(),
        };
        relative
            .components()
            .map(|component| match component {
                std::path::Component::Normal(name) => name.to_str(),
                _ => None,
            })
            .collect::<Option<_>>()?
    } else {
        let components: Vec<&str> = path
            .components()
            .map(|c| c.as_os_str().to_str())
            .collect::<Option<_>>()?;
        let repo_idx = components.iter().rposition(|c| *c == "repository")?;
        components[repo_idx + 1..].to_vec()
    };
    if components.len() < 4 {
        return None;
    }
    let version = components[components.len() - 2].to_string();
    let artifact = components[components.len() - 3].to_string();
    let group = components[..components.len() - 3].join(".");
    Some((group, artifact, version))
}

/// A classpath entry as a dependency at `scope`, named by its repository
/// coordinates where its path has them and by its file name otherwise.
pub(super) fn dependency_config(
    path: &str,
    scope: &str,
    repository: Option<&Path>,
) -> Option<DependencyConfig> {
    let (group, artifact, version) =
        match derive_gav_from_repository_path(Path::new(path), repository) {
            Some(gav) => gav,
            None => {
                let file_name = Path::new(path).file_name()?.to_string_lossy();
                match parse_jar_gav(&file_name) {
                    Some((group, artifact)) => (group, artifact, "unknown".to_string()),
                    None => {
                        let stem = Path::new(path).file_stem()?.to_string_lossy().into_owned();
                        ("unknown".to_string(), stem, "unknown".to_string())
                    }
                }
            }
        };
    Some(DependencyConfig {
        id: format!("{group}:{artifact}:{version}"),
        group,
        artifact,
        version,
        classifier: None,
        path: path.to_string(),
        source_path: None,
        scope: scope.to_string(),
        direct: true,
    })
}

#[cfg(test)]
mod tests {
    use super::super::parse_reactor;
    use super::*;

    /// REQ-9985: each compilation takes the `jdkToolchain` of its own
    /// execution, else the compiler plugin's, else the JDK
    /// `maven-toolchains-plugin` selects, and the version requirement picks a
    /// JDK of `toolchains.xml` as Maven matches it.
    #[test]
    fn a_compilation_takes_its_toolchains_jdk() {
        let reactor = parse_reactor(
            r#"<projects>
              <project><artifactId>check_api</artifactId><build><directory>/r/a/target</directory>
                <plugins><plugin><artifactId>maven-compiler-plugin</artifactId>
                  <executions><execution><id>default-compile</id>
                    <configuration><jdkToolchain><version>21</version></jdkToolchain>
                      </configuration>
                  </execution></executions>
                </plugin></plugins></build></project>
              <project><artifactId>tests</artifactId><build><directory>/r/b/target</directory>
                <plugins>
                  <plugin><artifactId>maven-toolchains-plugin</artifactId>
                    <configuration><toolchains><jdk><version>[17,)</version></jdk>
                      </toolchains></configuration>
                  </plugin>
                  <plugin><artifactId>maven-compiler-plugin</artifactId>
                    <executions><execution><id>default-testCompile</id>
                      <configuration><jdkToolchain><version>25</version></jdkToolchain>
                        </configuration>
                    </execution></executions>
                  </plugin>
                </plugins></build></project>
              <project><artifactId>plain</artifactId><build><directory>/r/c/target</directory>
                </build></project>
            </projects>"#,
        );
        let specs: Vec<[Option<&str>; 2]> = reactor
            .iter()
            .map(|p| [p.toolchains[0].as_deref(), p.toolchains[1].as_deref()])
            .collect();
        assert_eq!(
            specs,
            [
                [Some("21"), None],
                [Some("[17,)"), Some("25")],
                [None, None]
            ]
        );
        assert_eq!(reactor[0].outputs[0], Path::new("/r/a/target/classes"));
        let toolchains = Toolchains::parse(
            r#"<toolchains>
              <toolchain><type>jdk</type><provides><version>17</version></provides>
                <configuration><jdkHome>/jdk/17</jdkHome></configuration></toolchain>
              <toolchain><type>jdk</type><provides><version>21</version></provides>
                <configuration><jdkHome>/jdk/21</jdkHome></configuration></toolchain>
            </toolchains>"#,
        );
        assert_eq!(toolchains.home("21").as_deref(), Some("/jdk/21"));
        assert_eq!(toolchains.home("[18,)").as_deref(), Some("/jdk/21"));
        assert_eq!(toolchains.home("[17,21)").as_deref(), Some("/jdk/17"));
        assert_eq!(toolchains.home("25"), None);
        assert!(version_meets("1.8", "8"));
        assert!(!version_meets("21", "(21,25]"));
    }

    #[test]
    fn a_toolchain_the_host_meets_is_the_hosts() {
        let none = Toolchains::default();
        let jdk = |feature| HostJdk {
            home: Some(PathBuf::from("/jdk/host")),
            feature: Some(feature),
        };
        assert!(!jdk(8).differs_for("1.8", &none));
        assert!(!jdk(21).differs_for("[17,)", &none));
        assert!(!jdk(21).differs_for("21", &none));
        assert!(jdk(17).differs_for("[21,)", &none));
        assert!(jdk(21).differs_for("17", &none));
        let unknown = HostJdk {
            home: None,
            feature: None,
        };
        assert!(unknown.differs_for("17", &none));

        let installed = Toolchains::parse(
            r#"<toolchains>
              <toolchain><type>jdk</type><provides><version>17</version></provides>
                <configuration><jdkHome>/jdk/17</jdkHome></configuration></toolchain>
              <toolchain><type>jdk</type><provides><version>21</version></provides>
                <configuration><jdkHome>/jdk/host</jdkHome></configuration></toolchain>
            </toolchains>"#,
        );
        assert!(jdk(21).differs_for("[17,)", &installed));
        assert!(!jdk(21).differs_for("21", &installed));
    }

    /// Only a source level can select a JDK older than the host.
    #[test]
    fn compatible_toolchains_cover_both_ends_of_the_host_range() {
        let installed = Toolchains::parse(
            r#"<toolchains>
              <toolchain><type>jdk</type><provides><version>25</version></provides>
                <configuration><jdkHome>/jdk/25</jdkHome></configuration></toolchain>
              <toolchain><type>jdk</type><provides><version>17</version></provides>
                <configuration><jdkHome>/jdk/17</jdkHome></configuration></toolchain>
              <toolchain><type>jdk</type><provides><version>11</version></provides>
                <configuration><jdkHome>/jdk/11</jdkHome></configuration></toolchain>
              <toolchain><type>jdk</type><provides><version>8</version></provides>
                <configuration><jdkHome>/jdk/8</jdkHome></configuration></toolchain>
            </toolchains>"#,
        );
        let host = HostJdk {
            home: None,
            feature: Some(21),
        };
        assert_eq!(
            host.compatible_toolchain(Some(25), None, &installed)
                .as_deref(),
            Some("/jdk/25")
        );
        assert_eq!(host.compatible_toolchain(None, Some(17), &installed), None);
        assert_eq!(host.compatible_toolchain(Some(7), None, &installed), None);
        for (level, home) in [(5, "/jdk/8"), (6, "/jdk/11"), (7, "/jdk/17")] {
            assert_eq!(
                host.compatible_toolchain(None, Some(level), &installed)
                    .as_deref(),
                Some(home)
            );
        }
    }

    #[test]
    fn derive_gav_from_repository_path_reads_real_coordinates() {
        let path = Path::new(
            "/home/u/.m2/repository/\
                io/dropwizard/metrics/metrics-core/3.2.5/metrics-core-3.2.5.jar",
        );
        assert_eq!(
            derive_gav_from_repository_path(path, None),
            Some((
                "io.dropwizard.metrics".to_string(),
                "metrics-core".to_string(),
                "3.2.5".to_string(),
            ))
        );
    }

    #[test]
    fn derive_gav_from_repository_path_distinguishes_same_artifact_different_groups() {
        let a = derive_gav_from_repository_path(
            Path::new(
                "/home/u/.m2/repository/\
                io/dropwizard/metrics/metrics-core/3.2.5/metrics-core-3.2.5.jar",
            ),
            None,
        );
        let b = derive_gav_from_repository_path(
            Path::new(
                "/home/u/.m2/repository/\
                io/dropwizard/metrics5/metrics-core/5.0.0-rc17/metrics-core-5.0.0-rc17.jar",
            ),
            None,
        );
        assert_ne!(a, b);
    }

    #[test]
    fn derive_gav_from_repository_path_none_outside_a_repository_root() {
        assert_eq!(
            derive_gav_from_repository_path(
                Path::new("/some/other/place/metrics-core-3.2.5.jar"),
                None
            ),
            None
        );
    }

    #[test]
    fn evaluated_repository_defines_the_coordinate_boundary() {
        let repository = Path::new("/data/m2cache");
        let jar = repository.join("com/repository/example/lib/1.0/lib-1.0-tests.jar");
        assert_eq!(
            derive_gav_from_repository_path(&jar, Some(repository)),
            Some(("com.repository.example".into(), "lib".into(), "1.0".into()))
        );
        for path in [
            "/data/m2cache-other/com/example/lib/1.0/lib-1.0.jar",
            "/some/repository/com/example/lib/1.0/lib-1.0.jar",
        ] {
            assert_eq!(
                derive_gav_from_repository_path(Path::new(path), Some(repository)),
                None,
                "{path} is outside the evaluated repository"
            );
        }
    }

    #[test]
    fn the_local_repository_is_the_first_evaluated_line() {
        assert_eq!(
            evaluated_local_repository("/home/u/.m2/repository\n/home/u/.m2/repository\n"),
            Some(PathBuf::from("/home/u/.m2/repository"))
        );
        assert_eq!(
            evaluated_local_repository("\n  /repo  \n"),
            Some(PathBuf::from("/repo"))
        );
        assert_eq!(
            evaluated_local_repository("null object or invalid expression"),
            None
        );
        assert_eq!(evaluated_local_repository(""), None);
    }

    #[test]
    fn dependency_config_keeps_unversioned_jars_without_dash() {
        let dep = dependency_config("/opt/jdk/lib/tools.jar", "compile", None)
            .expect("unversioned jar outside repository layout must not be dropped");
        assert_eq!(dep.artifact, "tools");
        assert_eq!(dep.path, "/opt/jdk/lib/tools.jar");
        assert_eq!(dep.scope, "compile");
    }

    #[test]
    fn version_meets_matches_normalized_minor_and_patch_versions() {
        assert!(version_meets("21.0", "21"));
        assert!(version_meets("21.0.0", "21"));
        assert!(version_meets("1.8", "8"));
        assert!(!version_meets("21.0.2", "21"));
        assert!(!version_meets("1.8.0_412", "8"));
        assert!(version_meets("21.0.2", "[21,22)"));
        assert!(version_meets("17.0.12", "[17,18)"));
        assert!(!version_meets("17.0.12", "21"));
    }
}
