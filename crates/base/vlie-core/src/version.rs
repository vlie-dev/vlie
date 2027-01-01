// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Target language version types shared by the project model, the Salsa
//! database, and the syntax analysis's version-gating checks.
//!
//! See `project/specs/SPC-0180-target-language-versions.md` for the version
//! catalog and the rationale behind the floor each type enforces.

use crate::{KotlinCompilerVersion, KotlinFeatures, KotlincChange};

/// A Java language version (e.g. `8`, `11`, `17`, `21`).
///
/// `vlie` supports Java 8 as its floor — the lowest version still common in
/// real-world projects and libraries — through `LATEST`, the newest version
/// the parser/syntax analysis are written against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JavaVersion(pub u8);

impl JavaVersion {
    pub const MIN: JavaVersion = JavaVersion(8);
    pub const V14: JavaVersion = JavaVersion(14);
    pub const V16: JavaVersion = JavaVersion(16);
    pub const V17: JavaVersion = JavaVersion(17);
    pub const V21: JavaVersion = JavaVersion(21);
    /// Java 25 — introduces `import module M;` as a final feature (JEP 511).
    pub const V25: JavaVersion = JavaVersion(25);
    /// Java 26.
    pub const V26: JavaVersion = JavaVersion(26);
    /// Java 27.
    pub const V27: JavaVersion = JavaVersion(27);
    /// Latest supported release (27) — the default target.
    pub const LATEST: JavaVersion = JavaVersion(27);

    /// Whether this release restricts `text` as a type identifier (JLS 3.9),
    /// so that it names no type. Below the release that restricted it, the
    /// name is an ordinary identifier: `var` there names a type like any
    /// other, rather than declaring a local whose type is inferred.
    pub fn restricts_type_name(self, text: &str) -> bool {
        RESTRICTED_TYPE_NAMES
            .iter()
            .any(|(name, from)| *name == text && self >= *from)
    }
}

/// The type identifiers JLS 3.9 restricts, each with the release that
/// restricted it. Below it the name is an ordinary identifier, on which javac
/// only warns.
const RESTRICTED_TYPE_NAMES: &[(&str, JavaVersion)] = &[
    ("var", JavaVersion(10)),
    ("yield", JavaVersion(14)),
    ("record", JavaVersion(16)),
    ("sealed", JavaVersion(17)),
    ("permits", JavaVersion(17)),
];

impl Default for JavaVersion {
    fn default() -> Self {
        Self::LATEST
    }
}

/// A Java language feature whose legality a release decides, as javac's
/// `Source.Feature` lists them (ADR-0392). Every Java gate reads
/// [`JavaFeature::status`], so a release number is written only in
/// [`JAVA_FEATURES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JavaFeature {
    SwitchExpressions,
    TextBlocks,
    PatternMatchingInstanceof,
    Records,
    SealedClasses,
    PatternMatchingSwitch,
    RecordPatterns,
    UnnamedVariables,
    ModuleImports,
    CompactSourceFiles,
    /// Primitive types in patterns, `instanceof` and `switch` (JEP 507), a
    /// preview through Java 27 (JEP 530 and its successor).
    PrimitivePatterns,
    /// Private methods in an interface (JEP 213).
    PrivateInterfaceMethods,
    /// `@SafeVarargs` on a private instance method (JEP 213).
    PrivateSafeVarargs,
    /// A diamond on an anonymous class creation (JEP 213).
    DiamondWithAnonymousClass,
    /// An effectively final variable as a `try` resource (JEP 213).
    TryResourceVariables,
    /// A module declaration (JEP 261).
    Modules,
    /// No deprecation warning for the type an import names (JEP 211); javac's
    /// `DEPRECATION_ON_IMPORT` holds below it. No source uses this feature,
    /// so it reports nothing; it only marks the release.
    ImportDeprecationElided,
    /// `var` on implicitly typed lambda parameters (JEP 323).
    VarLambdaParameters,
    /// Several labels in one `case` (JEP 361).
    SwitchMultipleCaseLabels,
    /// A switch rule, `case L ->` (JEP 361).
    SwitchRules,
    /// A local enum, record or interface (JEP 395).
    LocalTypeDeclarations,
    /// A static member of an inner class (JEP 395).
    StaticMembersOfInnerClasses,
    /// A type in `instanceof` that isn't reifiable, which a cast to it
    /// checks safely (JEP 394).
    ReifiableTypesInstanceof,
    /// `case null` (JEP 441).
    CaseNull,
    /// An unconditional pattern in `instanceof` (JEP 441).
    UnconditionalInstanceofPattern,
    /// Statements before an explicit constructor invocation (JEP 513).
    FlexibleConstructorBodies,
    /// `requires transitive java.base` (JEP 511). A feature added after it
    /// takes its place in the assertion over [`JAVA_FEATURES`].
    JavaBaseTransitive,
}

/// One row of the feature table: the release that finalized the feature, the
/// releases in which it was a preview, and the code a use below it reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JavaFeatureRow {
    pub feature: JavaFeature,
    /// The release that made the feature final.
    pub release: JavaVersion,
    /// The releases in which the feature was a preview.
    pub preview: &'static [u8],
    /// The feature as a diagnostic names it, for a code that names its
    /// feature, `JFeatureBelowMinVersion`.
    pub name: &'static str,
    /// Whether javac reports every use of the feature, as it does for one it
    /// checks while attributing each declaration, rather than only the first
    /// use in a file.
    pub every_use: bool,
}

/// How a release treats a feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeatureStatus {
    /// The feature is final in the release.
    Final,
    /// The feature is a preview in the release, legal only with preview on.
    Preview,
    /// The release doesn't have the feature.
    Absent,
}

/// The Java feature table, one row per feature in the order of
/// [`JavaFeature`], from javac's `Source.Feature` and the JEPs that finalized
/// each feature.
pub const JAVA_FEATURES: &[JavaFeatureRow] = &[
    JavaFeatureRow {
        feature: JavaFeature::SwitchExpressions,
        release: JavaVersion(14),
        preview: &[12, 13],
        name: "a switch expression",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::TextBlocks,
        release: JavaVersion(15),
        preview: &[13, 14],
        name: "a text block",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::PatternMatchingInstanceof,
        release: JavaVersion(16),
        preview: &[14, 15],
        name: "a pattern in instanceof",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::Records,
        release: JavaVersion(16),
        preview: &[14, 15],
        name: "a record",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::SealedClasses,
        release: JavaVersion(17),
        preview: &[15, 16],
        name: "a sealed class",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::PatternMatchingSwitch,
        release: JavaVersion(21),
        preview: &[17, 18, 19, 20],
        name: "a pattern in switch",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::RecordPatterns,
        release: JavaVersion(21),
        preview: &[19, 20],
        name: "a record pattern",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::UnnamedVariables,
        release: JavaVersion(22),
        preview: &[21],
        name: "an unnamed variable",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::ModuleImports,
        release: JavaVersion(25),
        preview: &[23, 24],
        name: "a module import",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::CompactSourceFiles,
        release: JavaVersion(25),
        preview: &[21, 22, 23, 24],
        name: "a compact source file",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::PrimitivePatterns,
        // Not final in any release Vlie supports.
        release: JavaVersion(u8::MAX),
        preview: &[23, 24, 25, 26, 27],
        name: "a primitive type in a pattern",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::PrivateInterfaceMethods,
        release: JavaVersion(9),
        preview: &[],
        name: "A private interface method",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::PrivateSafeVarargs,
        release: JavaVersion(9),
        preview: &[],
        name: "@SafeVarargs on a private method",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::DiamondWithAnonymousClass,
        release: JavaVersion(9),
        preview: &[],
        name: "A diamond on an anonymous class",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::TryResourceVariables,
        release: JavaVersion(9),
        preview: &[],
        name: "A variable as a try resource",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::Modules,
        release: JavaVersion(9),
        preview: &[],
        name: "A module declaration",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::ImportDeprecationElided,
        release: JavaVersion(9),
        preview: &[],
        name: "An import without deprecation warnings",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::VarLambdaParameters,
        release: JavaVersion(11),
        preview: &[],
        name: "'var' on a lambda parameter",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::SwitchMultipleCaseLabels,
        release: JavaVersion(14),
        preview: &[12, 13],
        name: "Several labels in one case",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::SwitchRules,
        release: JavaVersion(14),
        preview: &[12, 13],
        name: "A switch rule",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::LocalTypeDeclarations,
        release: JavaVersion(16),
        preview: &[15],
        name: "A local enum, record or interface",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::StaticMembersOfInnerClasses,
        release: JavaVersion(16),
        preview: &[15],
        name: "A static member of an inner class",
        every_use: true,
    },
    JavaFeatureRow {
        feature: JavaFeature::ReifiableTypesInstanceof,
        release: JavaVersion(16),
        preview: &[14, 15],
        name: "A non-reifiable type in instanceof",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::CaseNull,
        release: JavaVersion(21),
        preview: &[17, 18, 19, 20],
        name: "'case null'",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::UnconditionalInstanceofPattern,
        release: JavaVersion(21),
        preview: &[],
        name: "An unconditional pattern in instanceof",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::FlexibleConstructorBodies,
        release: JavaVersion(25),
        preview: &[22, 23, 24],
        name: "A statement before super() or this()",
        every_use: false,
    },
    JavaFeatureRow {
        feature: JavaFeature::JavaBaseTransitive,
        release: JavaVersion(25),
        preview: &[24],
        name: "'requires transitive java.base'",
        every_use: false,
    },
];

// `JavaFeature::row` indexes the table by the feature.
const _: () = {
    let mut index = 0;
    while index < JAVA_FEATURES.len() {
        assert!(JAVA_FEATURES[index].feature as usize == index);
        index += 1;
    }
    assert!(JavaFeature::JavaBaseTransitive as usize + 1 == index);
};

impl JavaFeature {
    /// The feature's row of [`JAVA_FEATURES`].
    pub fn row(self) -> &'static JavaFeatureRow {
        &JAVA_FEATURES[self as usize]
    }

    /// How `versions` treat the feature: as [`status`](Self::status) says,
    /// except that `-XDforcePreview` makes a feature the release has a
    /// preview, as javac's `Preview.isPreview` does for every feature it
    /// checks.
    pub fn status_in(self, versions: &TargetVersions) -> FeatureStatus {
        match self.status(versions.java) {
            FeatureStatus::Final if versions.java_force_preview => FeatureStatus::Preview,
            status => status,
        }
    }

    /// Whether source compiled under `versions` may use the feature: its
    /// release has it, and `-XDforcePreview` with preview off doesn't make it
    /// a disabled preview, as javac's `Attr` reads `allowPatternSwitch`.
    pub fn allowed_in(self, versions: &TargetVersions) -> bool {
        self.status(versions.java) == FeatureStatus::Final
            && (!versions.java_force_preview || versions.java_preview)
    }

    /// Whether javac's parser reads the feature's syntax under `versions`, as
    /// `Source.Feature.allowedInSource` decides: the release has it, or has
    /// it as a preview and is the compiler's own.
    pub fn parsed_in(self, versions: &TargetVersions) -> bool {
        match self.status(versions.java) {
            FeatureStatus::Final => true,
            FeatureStatus::Preview => versions.java == versions.java_compiler,
            FeatureStatus::Absent => false,
        }
    }

    /// How `release` treats the feature.
    pub fn status(self, release: JavaVersion) -> FeatureStatus {
        let row = self.row();
        if release >= row.release {
            FeatureStatus::Final
        } else if row.preview.contains(&release.0) {
            FeatureStatus::Preview
        } else {
            FeatureStatus::Absent
        }
    }
}

/// The Kotlin language version Vlie analyzes a source by (e.g. `2.1`).
///
/// 2.0 is the oldest supported version and [`LATEST`](Self::LATEST) the
/// newest the parser and the syntax analysis are written against. A value
/// never holds an older version: [`new`](Self::new), through which every
/// declared version is read, raises it to [`MIN`](Self::MIN), so a project
/// that declares one is analyzed by the rules of 2.0 (REQ-1173) and no
/// consumer checks for it. It says nothing about the metadata version of a
/// compiled library, which may be any.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KotlinVersion {
    major: u8,
    minor: u8,
}

impl KotlinVersion {
    /// The version `major.minor`, or [`MIN`](Self::MIN) when that is older.
    pub const fn new(major: u8, minor: u8) -> Self {
        // Not `Self::MIN`, which is itself built here.
        if major < 2 {
            Self { major: 2, minor: 0 }
        } else {
            Self { major, minor }
        }
    }

    /// The major number, `2` in 2.1.
    pub const fn major(self) -> u8 {
        self.major
    }

    /// The minor number, `1` in 2.1.
    pub const fn minor(self) -> u8 {
        self.minor
    }

    pub const MIN: KotlinVersion = KotlinVersion::new(2, 0);
    pub const V2_0: KotlinVersion = Self::MIN;
    pub const V2_1: KotlinVersion = KotlinVersion::new(2, 1);
    pub const V2_2: KotlinVersion = KotlinVersion::new(2, 2);
    pub const V2_3: KotlinVersion = KotlinVersion::new(2, 3);
    pub const V2_4: KotlinVersion = KotlinVersion::new(2, 4);
    pub const V2_5: KotlinVersion = KotlinVersion::new(2, 5);
    /// Latest stable release (2.5) — the default target.
    pub const LATEST: KotlinVersion = Self::V2_5;
}

impl Default for KotlinVersion {
    fn default() -> Self {
        Self::LATEST
    }
}

/// Error parsing a `"major.minor"` Kotlin version string (e.g. from
/// `.vlie.toml`'s `[project].kotlin_version`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid Kotlin version {0:?}, expected \"major.minor\" (e.g. \"2.0\")")]
pub struct ParseKotlinVersionError(String);

impl std::str::FromStr for KotlinVersion {
    type Err = ParseKotlinVersionError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (major, minor) = s
            .split_once('.')
            .ok_or_else(|| ParseKotlinVersionError(s.to_string()))?;
        match (version_number(major), version_number(minor)) {
            (Some(major), Some(minor)) => Ok(KotlinVersion::new(major, minor)),
            _ => Err(ParseKotlinVersionError(s.to_string())),
        }
    }
}

/// The number one part of a version spells in digits alone. Rust's parser
/// also takes a leading `+`, which no version has.
pub(crate) fn version_number<T: std::str::FromStr>(text: &str) -> Option<T> {
    text.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| text.parse().ok())
        .flatten()
}

/// The `"major.minor"` form [`KotlinVersion`] parses from.
impl std::fmt::Display for KotlinVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

impl KotlinVersion {
    /// The language version of a Kotlin release as a build states it, such as
    /// `"2.1.20"`, `"1.9.0-RC"` or `"2.0"`: its major and minor numbers.
    /// Accepts two or three numeric components and an optional release suffix.
    pub fn of_release(s: &str) -> Option<Self> {
        KotlinCompilerVersion::of_release(s).map(KotlinCompilerVersion::language_version)
    }

    /// The first kotlinc release that refuses this language version, if one
    /// does: 2.5.0 accepts none before 2.2.
    pub fn refused_from(self) -> Option<KotlinCompilerVersion> {
        (self < Self::V2_2).then_some(KotlinCompilerVersion::new(2, 5, 0))
    }

    /// The language version kotlinc's arguments `args` select through
    /// `-language-version <ver>` or `-language-version=<ver>`, the last valid
    /// setting winning.
    pub fn from_compiler_args<S: AsRef<str>>(args: &[S]) -> Option<Self> {
        let mut version = None;
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            let arg = arg.as_ref();
            let raw = if let Some(val) = arg.strip_prefix("-language-version=") {
                Some(val)
            } else if arg == "-language-version" {
                iter.next().map(AsRef::as_ref)
            } else {
                None
            };
            if let Some(parsed) = raw.and_then(Self::of_release) {
                version = Some(parsed);
            }
        }
        version
    }
}

/// The resolved Java/Kotlin target versions for a workspace.
///
/// Defaults to [`JavaVersion::LATEST`]/[`KotlinVersion::LATEST`] when no
/// project-model detection result is available, so checks never gate against
/// an unintentionally low floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TargetVersions {
    pub java: JavaVersion,
    pub kotlin: KotlinVersion,
    /// Whether the module compiles Java with `--enable-preview`, which
    /// accepts the preview features of the compiler's latest release
    /// (ADR-0392).
    pub java_preview: bool,
    /// Whether the module compiles Java with `-XDforcePreview`, which makes
    /// every feature javac checks a preview feature (`Preview.isPreview`,
    /// ADR-0550).
    pub java_force_preview: bool,
    /// Whether `java` is the `--release` the build compiles with, which
    /// also selects the JDK classes the code sees (REQ-9773). A source level
    /// alone, as `-source 11` on a newer JDK, leaves every JDK class visible,
    /// as javac does.
    pub java_release: bool,
    /// The feature version of the Java Development Kit whose javac compiles
    /// the code: the build's toolchain JDK, or else the detected one. It
    /// decides which class-file versions the code reads (REQ-9472) and
    /// whether the target is the compiler's own preview release.
    pub java_compiler: JavaVersion,
    /// The Kotlin language features the module's compiler arguments turn on
    /// or off by name, which decide the level of a diagnostic whose level
    /// depends on one (REQ-3418).
    pub kotlin_features: KotlinFeatures,
    /// The version of the kotlinc that builds the code, or `None` where the
    /// build doesn't state it. It decides which changes kotlinc made at an
    /// unchanged language version apply ([`Self::kotlinc_has`]).
    pub kotlin_compiler: Option<KotlinCompilerVersion>,
}

impl TargetVersions {
    /// Whether the kotlinc that builds the code has `change`. An unknown
    /// compiler counts as the newest one that accepts the language version.
    pub fn kotlinc_has(&self, change: KotlincChange) -> bool {
        match self.kotlin_compiler {
            Some(compiler) => compiler >= change.since(),
            None => self
                .kotlin
                .refused_from()
                .is_none_or(|refusing| change.since() < refusing),
        }
    }

    /// Whether the Kotlin language feature `feature` is enabled for code
    /// compiled under these versions.
    pub fn kotlin_feature_enabled(&self, feature: &str) -> bool {
        self.kotlin_features.enabled(feature, self.kotlin)
    }

    /// The newest class-file major version the compiling JDK's javac reads
    /// without a warning, its `ClassFile.Version.MAX`: release N writes
    /// major version N + 44 (JVM Spec 4.1).
    pub fn max_class_major(&self) -> u16 {
        u16::from(self.java_compiler.0) + 44
    }
}

/// Parse the JDK feature version from the text of a JDK `release` file:
/// `21` for `"21.0.2"`, `26` for `"26-ea+12"`, and `8` for `"1.8.0_402"`.
pub fn parse_jdk_release_feature_version(release: &str) -> Option<u32> {
    let version = release
        .lines()
        .find_map(|l| l.strip_prefix("JAVA_VERSION="))?
        .trim()
        .trim_matches('"');
    let version = version.strip_prefix("1.").unwrap_or(version);
    version_number(version.split(['.', '+', '-', '_']).next()?)
}
