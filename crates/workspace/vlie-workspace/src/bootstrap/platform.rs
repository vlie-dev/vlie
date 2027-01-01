// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Select Java and Kotlin toolchain and release platforms.

use super::*;

/// `javac` with the `--system` the compilations on `platforms` compile with
/// when each reads the platform of a toolchain JDK other than the workspace's
/// (REQ-9985): Java 25's javac compiles against another JDK's modules only
/// through `--system`, as the conformance oracle runs such a build
/// (REQ-7063), so `Arguments.validate` gives no `source.no.system.modules.path`
/// for it. Options that name a `--system` of their own keep it.
pub fn toolchain_system<'a>(
    mut javac: vlie_salsa::JavacOptions,
    platforms: impl IntoIterator<Item = Option<&'a vlie_salsa::PlatformArchive>>,
    workspace_platform: Option<&vlie_salsa::PlatformArchive>,
) -> vlie_salsa::JavacOptions {
    if javac.system.is_some() {
        return javac;
    }
    let mut platforms = platforms.into_iter();
    let Some(Some(first)) = platforms.next() else {
        return javac;
    };
    // `ct.sym` at a release is `--release`'s view, never a `--system`.
    if first.release.is_none()
        && Some(first) != workspace_platform
        && platforms.all(|p| p == Some(first))
    {
        javac.system = Some(smol_str::SmolStr::new(first.path.to_string_lossy()));
    }
    javac
}

type ToolchainPlatformKey = (PathBuf, Option<u8>);
type ToolchainPlatformResult = (
    Option<vlie_salsa::PlatformArchive>,
    Option<UnreadableToolchain>,
);

/// Per-scan cache of JDK `release` file reads, `ct.sym` release views, and
/// alternate toolchain runtime-image probes so multi-module/multi-compilation
/// workspaces inspect each distinct `(java_home, release)` at most once.
#[derive(Default)]
pub struct PlatformCache {
    detected_feature: Option<Option<u32>>,
    toolchain_compilers: FxHashMap<String, Option<vlie_core::JavaVersion>>,
    release_views: FxHashMap<(u16, Option<String>), Option<vlie_salsa::PlatformArchive>>,
    toolchain_platforms: FxHashMap<ToolchainPlatformKey, ToolchainPlatformResult>,
}

impl PlatformCache {
    /// Use a known host JDK feature for a platform selection pass.
    pub fn with_host_feature(feature: Option<u32>) -> Self {
        Self {
            detected_feature: Some(feature),
            ..Self::default()
        }
    }

    pub(super) fn detected_feature(&mut self) -> Option<u32> {
        *self.detected_feature.get_or_insert_with(detected_feature)
    }

    pub(super) fn host_compiler(&mut self) -> vlie_core::JavaVersion {
        self.detected_feature()
            .and_then(|feature| u8::try_from(feature).ok())
            .map_or(vlie_core::JavaVersion::LATEST, vlie_core::JavaVersion)
    }

    pub(super) fn toolchain_compiler(&mut self, home: &str) -> Option<vlie_core::JavaVersion> {
        if let Some(&cached) = self.toolchain_compilers.get(home) {
            return cached;
        }
        let version = toolchain_compiler(home);
        self.toolchain_compilers.insert(home.to_owned(), version);
        version
    }

    pub(super) fn release_view(
        &mut self,
        release: u16,
        java_home: Option<&str>,
    ) -> Option<vlie_salsa::PlatformArchive> {
        let key = (release, java_home.map(str::to_owned));
        self.release_views
            .entry(key)
            .or_insert_with(|| {
                release_ct_sym(release, java_home).map(|path| vlie_salsa::PlatformArchive {
                    path,
                    release: Some(release),
                })
            })
            .clone()
    }

    pub fn toolchain_platform(
        &mut self,
        home: &Path,
        level: Option<u8>,
    ) -> (
        Option<vlie_salsa::PlatformArchive>,
        Option<UnreadableToolchain>,
    ) {
        let key = (home.to_path_buf(), level);
        if let Some(cached) = self.toolchain_platforms.get(&key) {
            return cached.clone();
        }
        let host_feature = self.detected_feature();
        let result = toolchain_platform_with_host(home, level, host_feature);
        self.toolchain_platforms.insert(key, result.clone());
        result
    }
}

/// The `ct.sym` serving `--release` at `release`: the detected JDK's first so
/// every compilation at the same release shares one archive, or the toolchain
/// JDK's own `ct.sym` when the detected JDK does not hold `release` (for
/// example `--release 26` on a JDK 27 toolchain).
pub(super) fn release_ct_sym(release: u16, java_home: Option<&str>) -> Option<PathBuf> {
    if let Some((view, Some(_))) = platform_view(Some(release)) {
        return Some(view);
    }
    let home = Path::new(java_home?);
    let image = vlie_binary_archives::jdk_at(home).path()?.to_path_buf();
    vlie_library_index::jdk_release_view(&image, release)
}

/// The workspace's JDK view: the detected JDK's `ct.sym` at `release`, as
/// `javac --release` reads it, with that release, or else its runtime image
/// (jimage or rt.jar).
pub fn platform_view(release: Option<u16>) -> Option<(PathBuf, Option<u16>)> {
    let jdk = vlie_binary_archives::detect_jdk();
    let image = jdk.path()?;
    let view = release.and_then(|release| {
        Some((
            vlie_library_index::jdk_release_view(image, release)?,
            Some(release),
        ))
    });
    Some(view.unwrap_or_else(|| (image.to_path_buf(), None)))
}

/// Why the classpath a scan found falls short of the one the project model
/// names, each for the caller to report: the CLI on stderr, the language
/// server in its client's log.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ClasspathWarning {
    /// A toolchain JDK whose platform can't be read, so its compilations
    /// read the detected JDK's (REQ-9471).
    UnreadableToolchain(UnreadableToolchain),
    /// A dependency archive the model names that isn't on the classpath.
    UnresolvedArchive(vlie_sync_core::UnresolvedArchive),
}

impl std::fmt::Display for ClasspathWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnreadableToolchain(toolchain) => toolchain.fmt(f),
            Self::UnresolvedArchive(archive) => archive.fmt(f),
        }
    }
}

/// A toolchain JDK whose platform Vlie can't read, so the compilations on
/// it read the detected JDK's instead (REQ-9471).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UnreadableToolchain {
    /// The JDK's home, as the project model names it.
    pub home: PathBuf,
    /// Why its platform can't be read, with each cause.
    pub reason: String,
}

impl std::fmt::Display for UnreadableToolchain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the toolchain JDK at {} can't be read ({}), so its compilations read the \
             detected JDK's platform; repair or install the toolchain JDK and run \
             `vlie sync --resync`",
            self.home.display(),
            self.reason
        )
    }
}

/// The JDK platform a JVM compilation's Java sources read, and any warning
/// from an unreadable toolchain JDK.
///
/// A compilation with `--release` reads `ct.sym` at that release unless
/// `--enable-preview` targets the compiling JDK itself, in which case javac
/// reads that JDK's runtime image. An unrestricted compilation (no
/// `--release`) reads its toolchain JDK's runtime image, or the detected
/// host JDK's full runtime image (`host_platform`) when `java_home` is
/// unset or names a JDK with the same known feature version. A toolchain
/// whose feature version is unknown is still inspected. An unreadable
/// image produces a warning and falls back through `toolchain_platform`.
/// Both `scan_classpath` and `synced_modules` call this function so the
/// archive assigned to `Compilation::platform` is always present in the
/// classpath pool.
pub(super) fn java_compilation_platform(
    module: &vlie_project_model::ModuleConfig,
    compilation: &vlie_project_model::CompilationConfig,
    preview: bool,
    host: vlie_core::JavaVersion,
    host_platform: Option<&vlie_salsa::PlatformArchive>,
    cache: &mut PlatformCache,
) -> (
    Option<vlie_salsa::PlatformArchive>,
    Option<UnreadableToolchain>,
) {
    if !compilation.target_platform.uses_jvm() {
        return (None, None);
    }
    let release = module.release_of(compilation).filter(|&release| {
        let compiler = compilation
            .java_home
            .as_deref()
            .and_then(|home| cache.toolchain_compiler(home))
            .unwrap_or(host);
        !(preview && compiler.0 == release)
    });
    if let Some(release) = release
        && let Some(view) = cache.release_view(release.into(), compilation.java_home.as_deref())
    {
        return (Some(view), None);
    }
    if let Some(home) = module
        .platform_home(compilation)
        .or(compilation.java_home.as_deref())
    {
        let (platform, unreadable) =
            cache.toolchain_platform(Path::new(home), module.source_of(compilation));
        return (platform.or_else(|| host_platform.cloned()), unreadable);
    }
    (host_platform.cloned(), None)
}

/// Add `platform` and any JDK 8 boot companions beside it to `jars`,
/// reusing an already-computed hash when `jars` holds the same file at
/// another release.
pub(super) fn push_platform_archive(
    jars: &mut Vec<JarEntry>,
    platform: vlie_salsa::PlatformArchive,
) {
    let companions = vlie_binary_archives::jdk_boot_companion_jars(&platform.path);
    if !jars
        .iter()
        .any(|jar| jar.path == platform.path && jar.release == platform.release)
    {
        let hash = jars
            .iter()
            .find(|jar| jar.path == platform.path)
            .map_or_else(|| compute_file_hash(&platform.path), |jar| jar.hash);
        jars.push(match platform.release {
            Some(release) => JarEntry::at_release(platform.path, hash, release),
            None => JarEntry::new(platform.path, hash),
        });
    }
    for companion in companions {
        push_jdk_companion(jars, companion);
    }
}

/// The JDK platform a JVM compilation's Kotlin sources read, when the
/// compilation has Kotlin sources or Kotlin compiler options, and any warning
/// from an unreadable toolchain JDK.
///
/// Kotlinc restricts the JDK API surface only when `-Xjdk-release` is passed;
/// otherwise it compiles against its toolchain JDK (or the detected host JDK's
/// runtime image when `java_home` is unset or has the same known feature
/// version). A toolchain with an unknown feature version is still inspected;
/// an unreadable image warns and falls back through `toolchain_platform`.
/// Both `scan_classpath` and `synced_modules` call this function so the
/// archive assigned to `Compilation::kotlin_platform` is always present in
/// the classpath pool.
pub(super) fn kotlin_compilation_platform(
    module: &vlie_project_model::ModuleConfig,
    compilation: &vlie_project_model::CompilationConfig,
    kotlin_jdk_release: Option<u8>,
    host_platform: Option<&vlie_salsa::PlatformArchive>,
    cache: &mut PlatformCache,
) -> (
    Option<vlie_salsa::PlatformArchive>,
    Option<UnreadableToolchain>,
) {
    let has_kotlin = compilation.target_platform.uses_jvm()
        && (compilation.kotlin_compiler_args.is_some()
            || module.source_roots.iter().any(|r| {
                r.language.as_deref() == Some("kotlin")
                    && compilation.source_roots.contains(&r.path)
            }));
    if !has_kotlin {
        return (None, None);
    }
    if let Some(release) = kotlin_jdk_release
        && let Some(view) = cache.release_view(release.into(), compilation.java_home.as_deref())
    {
        return (Some(view), None);
    }
    if let Some(home) = compilation.java_home.as_deref() {
        let (platform, unreadable) = cache.toolchain_platform(Path::new(home), None);
        return (platform.or_else(|| host_platform.cloned()), unreadable);
    }
    (host_platform.cloned(), None)
}

fn toolchain_platform_with_host(
    home: &Path,
    level: Option<u8>,
    host_feature: Option<u32>,
) -> (
    Option<vlie_salsa::PlatformArchive>,
    Option<UnreadableToolchain>,
) {
    let feature = vlie_runtime::jdk_feature_version(home);
    if feature.is_some() && feature == host_feature {
        return (None, None);
    }
    let source = vlie_binary_archives::jdk_at(home);
    match vlie_binary_archives::check_jdk_readable(&source) {
        Ok(()) => (
            source.path().map(|path| vlie_salsa::PlatformArchive {
                path: path.to_path_buf(),
                release: None,
            }),
            None,
        ),
        Err(error) => {
            let reason = if matches!(&error, vlie_binary_archives::JdkError::NoJdk) {
                "no runtime image found under the toolchain home (expected lib/modules, \
                 jre/lib/rt.jar or lib/rt.jar)"
                    .to_owned()
            } else {
                let chain: Vec<String> =
                    std::iter::successors(Some(&error as &dyn std::error::Error), |e| e.source())
                        .map(ToString::to_string)
                        .collect();
                chain.join(": ")
            };
            let fallback_release = level
                .map(u16::from)
                .or_else(|| feature.and_then(|v| u16::try_from(v).ok()));
            let fallback = platform_view(fallback_release)
                .map(|(path, release)| vlie_salsa::PlatformArchive { path, release });
            let warning = UnreadableToolchain {
                home: home.to_path_buf(),
                reason,
            };
            (fallback, Some(warning))
        }
    }
}

/// The feature version of the JDK Vlie detects, read from its home's
/// `release` file.
fn detected_feature() -> Option<u32> {
    let detected = vlie_binary_archives::detect_jdk();
    let home = detected
        .path()?
        .ancestors()
        .find(|dir| dir.join("release").is_file())?;
    vlie_runtime::jdk_feature_version(home)
}

/// The JDK whose javac compiles a file no toolchain claims: the detected
/// one, or the latest supported release where none is found (REQ-9472).
pub(crate) fn detected_compiler() -> vlie_core::JavaVersion {
    detected_feature()
        .and_then(|feature| u8::try_from(feature).ok())
        .map_or(vlie_core::JavaVersion::LATEST, vlie_core::JavaVersion)
}

/// The feature version of the toolchain JDK at `home`, whose javac decides
/// which class-file versions its compilations read (REQ-9472).
pub(super) fn toolchain_compiler(home: &str) -> Option<vlie_core::JavaVersion> {
    vlie_runtime::jdk_feature_version(Path::new(home))
        .and_then(|feature| u8::try_from(feature).ok())
        .map(vlie_core::JavaVersion)
}

/// Add `companion`, a boot JAR beside a JDK 8 `rt.jar`, to `jars` as
/// platform classes, or mark it so where a dependency already listed it.
pub(super) fn push_jdk_companion(jars: &mut Vec<JarEntry>, companion: PathBuf) {
    match jars.iter_mut().find(|jar| jar.path == companion) {
        Some(jar) => jar.jdk_platform = true,
        None => {
            let hash = compute_file_hash(&companion);
            jars.push(JarEntry::jdk_companion(companion, hash));
        }
    }
}

/// The workspace's default JDK platform release across all modeled roots,
/// or `None` for the runtime image. Dependency JARs use each compilation's
/// own release.
///
/// It is the platform of a file no compilation holds; each JVM compilation
/// chooses its own platform via `java_compilation_platform` or
/// `kotlin_compilation_platform`. Any Java compilation compiling without
/// `--release` (or with `--enable-preview` on the compiling JDK) keeps the
/// runtime image as the workspace view; otherwise the highest `--release`
/// across Java compilations of all modeled roots wins.
pub fn jdk_view_release_across<'a>(
    configs: impl IntoIterator<Item = &'a vlie_project_model::ProjectConfig>,
    cache: &mut PlatformCache,
) -> Option<u16> {
    let mut release = None;
    let host = cache.host_compiler();
    for config in configs {
        for module in &config.modules {
            let java_roots: FxHashSet<&str> = module
                .source_roots
                .iter()
                .filter(|r| r.language.as_deref() == Some("java"))
                .map(|r| r.path.as_str())
                .collect();
            if java_roots.is_empty() {
                continue;
            }
            let mut saw_java_compilation = false;
            for compilation in module.effective_compilations() {
                if !compilation.target_platform.uses_jvm()
                    || !compilation
                        .source_roots
                        .iter()
                        .any(|r| java_roots.contains(r.as_str()))
                {
                    continue;
                }
                saw_java_compilation = true;
                let comp_args = compilation
                    .java_compiler_args
                    .as_ref()
                    .or(module.compiler.as_ref().map(|c| &c.java_compiler_args));
                let preview = comp_args
                    .is_some_and(|args| vlie_salsa::JavacOptions::parse(args).enable_preview);
                let compiler = compilation
                    .java_home
                    .as_deref()
                    .and_then(|home| cache.toolchain_compiler(home))
                    .unwrap_or(host);
                let comp_release = module
                    .release_of(&compilation)
                    .filter(|&r| !(preview && compiler.0 == r))?;
                release = release.max(Some(u16::from(comp_release)));
            }
            if !saw_java_compilation {
                let module_release = module.compiler.as_ref()?.java_release?;
                release = release.max(Some(u16::from(module_release)));
            }
        }
    }
    release
}

/// JEP 238 follows --release or the compiler JDK, independent of -source.
pub(super) fn jar_release(
    module: &vlie_project_model::ModuleConfig,
    compilation: &vlie_project_model::CompilationConfig,
    host: vlie_core::JavaVersion,
    cache: &mut PlatformCache,
) -> u16 {
    u16::from(module.release_of(compilation).unwrap_or_else(|| {
        compilation
            .java_home
            .as_deref()
            .and_then(|home| cache.toolchain_compiler(home))
            .unwrap_or(host)
            .0
    }))
}
