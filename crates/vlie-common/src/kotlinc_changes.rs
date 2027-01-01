// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The version of the Kotlin compiler a project is built with, and what
//! kotlinc changed between releases at an unchanged language version.
//!
//! See `project/specs/SPC-0180-target-language-versions.md` for the rule.

use crate::KotlinVersion;
use crate::version::version_number;

/// The version of a kotlinc release, such as `2.4.20` or `2.5.0-RC`.
///
/// It says which compiler builds the code, while [`KotlinVersion`] says which
/// language version that compiler applies. A pre-release comes before the
/// release it leads to. Unlike a language version, it keeps a version older
/// than the oldest supported one.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KotlinCompilerVersion {
    major: u8,
    minor: u8,
    patch: u16,
    stable: bool,
}

impl KotlinCompilerVersion {
    /// The stable release `major.minor.patch`.
    pub const fn new(major: u8, minor: u8, patch: u16) -> Self {
        Self {
            major,
            minor,
            patch,
            stable: true,
        }
    }

    /// The version a build states, such as `"2.1.20"`, `"2.5.0-RC2"` or
    /// `"2.0"`: two or three numbers and an optional suffix. A build number,
    /// as in `"2.4.21-release-301"`, belongs to the stable release, and any
    /// other suffix marks a pre-release.
    pub fn of_release(text: &str) -> Option<Self> {
        let (version, suffix) = text
            .split_once('-')
            .map_or((text, None), |(version, suffix)| (version, Some(suffix)));
        let mut parts = version.split('.');
        let major = version_number(parts.next()?)?;
        let minor = version_number(parts.next()?)?;
        let patch = parts.next().map_or(Some(0), version_number)?;
        if parts.next().is_some() {
            return None;
        }
        let stable = match suffix {
            None | Some("release") => true,
            Some("") => return None,
            Some(suffix) => {
                suffix.starts_with("release-") || suffix.bytes().all(|b| b.is_ascii_digit())
            }
        };
        Some(Self {
            stable,
            ..Self::new(major, minor, patch)
        })
    }

    /// The language version this compiler applies when the build states none.
    pub const fn language_version(self) -> KotlinVersion {
        KotlinVersion::new(self.major, self.minor)
    }
}

/// A change kotlinc made between releases without a language version that
/// turns it on, so that two releases disagree on one source.
///
/// Each entry holds from [`Self::since`] on, at every language version the
/// release accepts. [`TargetVersions::kotlinc_has`](crate::TargetVersions::kotlinc_has)
/// tells whether the compiler of a compilation has it, and a check that
/// depends on one asks there.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum KotlincChange {
    /// A compound assignment, `++` or `--` needs access to the setter, as `=`
    /// does.
    UpdateNeedsSetter,
    /// The subject of a `when` can't be destructured.
    DestructuringInWhenSubject,
    /// A projection that repeats the declared variance is redundant in any
    /// type, not in the types of declarations alone.
    RedundantProjectionInAnyType,
    /// A lambda of a constructor of a `java.util.function` interface is
    /// warned about when it gives `null` for a non-null result.
    SamConstructorResult,
    /// Two nullability defaults of one Java declaration have to agree, and
    /// JSpecify's `@NullUnmarked` ends an outer default.
    JavaScopeDefaults,
    /// A `when` statement has to cover a subject whose type is an intersection,
    /// a captured type or a type parameter, where an enum, a sealed type or
    /// `Boolean` is a part or a bound of it. The bounds of a type parameter
    /// count from language version 2.1 on.
    WhenOverCompoundType,
    /// `inline value class` is an error before language version 2.5.
    InlineValueConflict,
    /// `super.f()` may not leave out an argument whose default only a
    /// function that `f` overrides declares.
    SuperCallInheritedDefault,
    /// A function type takes `suspend` once.
    RepeatedSuspendInType,
    /// A `return` in a lambda of a parameter's default value is an error where
    /// the lambda is an inline function's too.
    ReturnInInlinedDefault,
    /// Calling a local of a function type reads it, so it has to be assigned.
    CalledLocalIsRead,
    /// A condition of a `when` that assigns the subject's variable ends the
    /// smart casts that later conditions give it.
    WhenSubjectAssignedInCondition,
    /// `jakarta.annotation` says what is nullable in Java.
    JakartaAnnotations,
    /// A Java value annotated as nullable is warned about where a `return`
    /// or a lambda gives it for a non-null result.
    JavaNullabilityOfReturnedValue,
    /// An explicit nullable type argument of a Java call is warned about where
    /// a non-null value is needed.
    ExplicitNullableJavaTypeArgument,
    /// A second `?` on a type is redundant.
    RedundantNullable,
    /// Context-sensitive resolution reports a name that ordinary lookup finds
    /// too.
    ContextSensitiveAmbiguity,
    /// `@Unmodifiable` and `@UnmodifiableView` make a Java collection
    /// read-only.
    JavaMutabilityAnnotations,
    /// `io.vertx.codegen.annotations.Nullable` says what is nullable in Java.
    VertxAnnotations,
    /// A comparison whose left operand is of a type parameter's type no
    /// longer gives either operand the other's type.
    TypeParameterEquality,
    /// A lambda doesn't convert to a sealed Java interface.
    NoSamConversionToSealedJava,
}

impl KotlincChange {
    /// The first release that has the change.
    pub const fn since(self) -> KotlinCompilerVersion {
        let version = KotlinCompilerVersion::new;
        match self {
            Self::UpdateNeedsSetter => version(2, 0, 10),
            Self::DestructuringInWhenSubject
            | Self::RedundantProjectionInAnyType
            | Self::SamConstructorResult
            | Self::JavaScopeDefaults => version(2, 0, 20),
            Self::WhenOverCompoundType
            | Self::InlineValueConflict
            | Self::SuperCallInheritedDefault => version(2, 1, 20),
            Self::RepeatedSuspendInType
            | Self::ReturnInInlinedDefault
            | Self::CalledLocalIsRead
            | Self::WhenSubjectAssignedInCondition
            | Self::JakartaAnnotations
            | Self::JavaNullabilityOfReturnedValue
            | Self::ExplicitNullableJavaTypeArgument => version(2, 2, 0),
            Self::RedundantNullable | Self::ContextSensitiveAmbiguity => version(2, 3, 0),
            Self::JavaMutabilityAnnotations | Self::VertxAnnotations => version(2, 3, 20),
            Self::TypeParameterEquality => version(2, 4, 0),
            Self::NoSamConversionToSealedJava => version(2, 5, 0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TargetVersions;

    #[test]
    fn a_compiler_version_reads_what_a_build_states() {
        let version = |text| KotlinCompilerVersion::of_release(text);
        assert_eq!(
            version("2.4.20"),
            Some(KotlinCompilerVersion::new(2, 4, 20))
        );
        assert_eq!(version("2.0"), Some(KotlinCompilerVersion::new(2, 0, 0)));
        assert_eq!(version("2.4.21-release-301"), version("2.4.21"));
        assert_eq!(
            version("1.9.25"),
            Some(KotlinCompilerVersion::new(1, 9, 25))
        );
        assert_eq!(version("2.4.21-release"), version("2.4.21"));
        assert_eq!(version("2.4.21-301"), version("2.4.21"));
        assert!(version("2.4.21-releaseCandidate") < version("2.4.21"));
        for text in [
            "", "2", "2.x", "2.4.", "2.4.bad", "2.4.0.1", "2.4.20-", "latest",
        ] {
            assert_eq!(version(text), None, "{text}");
        }
    }

    #[test]
    fn a_pre_release_comes_before_its_release() {
        let version = |text| KotlinCompilerVersion::of_release(text).unwrap();
        assert!(version("2.3.21") < version("2.4.0-RC"));
        assert!(version("2.4.0-RC") < version("2.4.0"));
        assert!(version("2.4.0") < version("2.4.10-Beta1"));
        assert!(version("2.4.9") < version("2.4.10"));
    }

    #[test]
    fn a_change_holds_from_its_release_on() {
        let has = |compiler: Option<&str>, language, change| {
            TargetVersions {
                kotlin: language,
                kotlin_compiler: compiler.map(|c| KotlinCompilerVersion::of_release(c).unwrap()),
                ..TargetVersions::default()
            }
            .kotlinc_has(change)
        };
        let change = KotlincChange::SuperCallInheritedDefault;
        for (compiler, expected) in [
            (Some("2.1.10"), false),
            (Some("2.1.20-RC"), false),
            (Some("2.1.20"), true),
            (Some("2.5.0"), true),
            (None, true),
        ] {
            assert_eq!(
                has(compiler, KotlinVersion::V2_1, change),
                expected,
                "{compiler:?}"
            );
        }
    }

    #[test]
    fn an_unknown_compiler_accepts_the_language_version() {
        // Release 2.5.0 refuses the language versions before 2.2, so no
        // compiler of such code has a change of that release.
        for (language, expected) in [
            (KotlinVersion::V2_0, false),
            (KotlinVersion::V2_1, false),
            (KotlinVersion::V2_2, true),
            (KotlinVersion::V2_5, true),
        ] {
            let versions = TargetVersions {
                kotlin: language,
                kotlin_compiler: None,
                ..TargetVersions::default()
            };
            assert_eq!(
                versions.kotlinc_has(KotlincChange::NoSamConversionToSealedJava),
                expected,
                "{language}"
            );
            assert!(versions.kotlinc_has(KotlincChange::TypeParameterEquality));
        }
    }
}
