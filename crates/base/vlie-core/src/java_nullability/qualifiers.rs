// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which nullability or mutability the annotations of one Java type give it
//! in a Kotlin compilation, for source and class files alike.
//!
//! An annotation that the compilation ignores says nothing: it neither hides
//! another annotation nor keeps the default of the scope away. Among those
//! that count, one read strictly prevails over one read as a warning, and two
//! of the same strength that contradict each other cancel out.

use super::{
    JavaAnnotationKind, JavaAnnotationReportLevel, JavaNullabilitySettings, is_jspecify_fqn,
};

/// What a nullability annotation says about the type it applies to.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum JavaNullness {
    NonNull,
    Nullable,
    /// The type stays a platform type, whatever its scope's default is.
    Unspecified,
}

/// A property that annotations give a Java type, and whether only a warning
/// reports what goes against it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct JavaQualifier<T> {
    pub value: T,
    pub for_warning: bool,
}

impl<T> JavaQualifier<T> {
    /// `value` read at `level`, or `None` when it is ignored.
    pub fn at_level(value: T, level: JavaAnnotationReportLevel) -> Option<Self> {
        match level {
            JavaAnnotationReportLevel::Ignore => None,
            JavaAnnotationReportLevel::Warn => Some(Self {
                value,
                for_warning: true,
            }),
            JavaAnnotationReportLevel::Strict => Some(Self {
                value,
                for_warning: false,
            }),
        }
    }

    /// The report level that gives this qualifier.
    pub fn level(&self) -> JavaAnnotationReportLevel {
        if self.for_warning {
            JavaAnnotationReportLevel::Warn
        } else {
            JavaAnnotationReportLevel::Strict
        }
    }
}

impl<T: Copy + PartialEq> JavaQualifier<T> {
    /// The qualifier that several annotations of one type agree on, in the
    /// order they are written, or `None` when two of the same strength
    /// contradict each other.
    pub fn agreed(qualifiers: impl IntoIterator<Item = Self>) -> Option<Self> {
        let mut qualifiers = qualifiers.into_iter();
        let first = qualifiers.next()?;
        qualifiers.try_fold(first, Self::prevailing)
    }

    fn prevailing(self, other: Self) -> Option<Self> {
        if self == other || (other.for_warning && !self.for_warning) {
            Some(self)
        } else if self.for_warning && !other.for_warning {
            Some(other)
        } else {
            None
        }
    }
}

/// A place in a Java declaration that a scope's default can reach.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum JavaTypePosition {
    Parameter,
    MethodReturn,
    Field,
    /// A type argument or an array element.
    Nested,
}

/// The positions a scope's default applies to.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct JavaTypePositions([bool; 4]);

impl JavaTypePositions {
    /// Every position.
    pub const ALL: Self = Self([true; 4]);

    /// Exactly `positions`.
    pub const fn of(positions: &[JavaTypePosition]) -> Self {
        let mut set = [false; 4];
        let mut i = 0;
        while i < positions.len() {
            set[positions[i] as usize] = true;
            i += 1;
        }
        Self(set)
    }

    /// Add what the `java.lang.annotation.ElementType` constant `name` names
    /// in a `@TypeQualifierDefault`.
    pub fn insert_element_type(&mut self, name: &str) {
        let position = match name {
            "PARAMETER" => JavaTypePosition::Parameter,
            "METHOD" => JavaTypePosition::MethodReturn,
            "FIELD" => JavaTypePosition::Field,
            "TYPE_USE" => {
                *self = Self::ALL;
                return;
            }
            _ => return,
        };
        self.0[position as usize] = true;
    }

    /// Whether there is none.
    pub fn is_empty(self) -> bool {
        self == Self::default()
    }

    fn contains(self, position: usize) -> bool {
        self.0[position]
    }
}

/// The nullability that an annotation of a class, package or module gives
/// the types in it that have none of their own.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct JavaScopeDefault {
    pub nullness: JavaQualifier<JavaNullness>,
    pub positions: JavaTypePositions,
    /// Whether a type variable keeps the nullability of its argument, as
    /// under `@NullMarked`, where another default reaches the variable too.
    pub keeps_type_variables: bool,
}

/// The defaults that hold in a declaration, from its module, its package,
/// the classes around it and its own annotations.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct JavaScopeDefaults([Option<JavaScopeDefault>; 4]);

impl JavaScopeDefaults {
    /// The default at `position`.
    pub fn get(&self, position: JavaTypePosition) -> Option<&JavaScopeDefault> {
        self.0[position as usize].as_ref()
    }

    /// Enter a scope inside the present one that declares `defaults`, in the
    /// order they are written. They replace those of the outer scopes at
    /// their positions, except where two of them cancel out.
    pub fn enter(
        &mut self,
        settings: &JavaNullabilitySettings,
        defaults: impl IntoIterator<Item = JavaScopeDefault>,
    ) {
        if settings.scope_defaults_disabled() {
            return;
        }
        // Outer `None`: nothing declared; inner `None`: a contradiction.
        let mut declared: [Option<Option<JavaScopeDefault>>; 4] = [None; 4];
        for default in defaults {
            for (index, slot) in declared.iter_mut().enumerate() {
                if !default.positions.contains(index) {
                    continue;
                }
                *slot = Some(match *slot {
                    None => Some(default),
                    Some(_) if !settings.agreeing_scope_defaults => Some(default),
                    Some(None) => None,
                    Some(Some(earlier)) => {
                        earlier
                            .nullness
                            .prevailing(default.nullness)
                            .map(|prevailing| {
                                if prevailing == earlier.nullness {
                                    earlier
                                } else {
                                    default
                                }
                            })
                    }
                });
            }
        }
        for (slot, declared) in self.0.iter_mut().zip(declared) {
            if let Some(Some(default)) = declared {
                *slot = Some(default);
            }
        }
    }
}

impl JavaNullabilitySettings {
    /// What the annotation `fqn` says about the nullability of the type it is
    /// on, when kotlinc knows it by name and the compilation reads it. `when`
    /// is the constant that `javax.annotation.Nonnull` states.
    pub fn nullness_of(
        &self,
        fqn: &str,
        when: Option<&str>,
    ) -> Option<JavaQualifier<JavaNullness>> {
        let nullness = java_nullness_annotation(fqn, when)?;
        let kind = if matches!(
            fqn,
            "org.springframework.lang.NonNull" | "org.springframework.lang.Nullable"
        ) {
            JavaAnnotationKind::Jsr305Qualifier
        } else {
            JavaAnnotationKind::DirectNullability
        };
        JavaQualifier::at_level(nullness, self.report_level_for(fqn, kind, None))
    }

    /// Whether the annotation `fqn` makes a Java collection read-only.
    pub fn read_only_of(&self, fqn: &str) -> Option<JavaQualifier<()>> {
        if !is_mutability_annotation_fqn(fqn) {
            return None;
        }
        JavaQualifier::at_level(
            (),
            self.report_level_for(fqn, JavaAnnotationKind::Mutability, None),
        )
    }

    /// The default that the annotation `fqn` gives its scope, when kotlinc
    /// knows it by name and the compilation reads it.
    pub fn scope_default_of(&self, fqn: &str) -> Option<JavaScopeDefault> {
        use JavaTypePosition::{Field, MethodReturn, Parameter};

        let (nullness, positions) = match fqn {
            "org.jspecify.annotations.NullMarked" | "org.jspecify.nullness.NullMarked" => {
                (JavaNullness::NonNull, JavaTypePositions::ALL)
            }
            "org.jspecify.annotations.NullUnmarked" if self.agreeing_scope_defaults => {
                (JavaNullness::Unspecified, JavaTypePositions::ALL)
            }
            "javax.annotation.ParametersAreNonnullByDefault" => {
                (JavaNullness::NonNull, JavaTypePositions::of(&[Parameter]))
            }
            "javax.annotation.ParametersAreNullableByDefault" => {
                (JavaNullness::Nullable, JavaTypePositions::of(&[Parameter]))
            }
            "org.springframework.lang.NonNullApi" => (
                JavaNullness::NonNull,
                JavaTypePositions::of(&[Parameter, MethodReturn]),
            ),
            "org.springframework.lang.NonNullFields" => {
                (JavaNullness::NonNull, JavaTypePositions::of(&[Field]))
            }
            _ => return None,
        };
        let jspecify = is_jspecify_fqn(fqn);
        let kind = if jspecify {
            JavaAnnotationKind::JSpecifyDefault
        } else {
            JavaAnnotationKind::Jsr305Qualifier
        };
        Some(JavaScopeDefault {
            nullness: JavaQualifier::at_level(nullness, self.report_level_for(fqn, kind, None))?,
            positions,
            keeps_type_variables: jspecify,
        })
    }

    /// Whether the compilation reads no default at all: ignoring all of
    /// JSR-305 or JSpecify turns off the defaults of both.
    fn scope_defaults_disabled(&self) -> bool {
        let ignored = JavaAnnotationReportLevel::Ignore;
        (self.jsr305_global == ignored
            && self.jsr305_migration == Some(ignored)
            && self.jsr305_user_defined.is_empty())
            || self.jspecify_level() == ignored
    }
}

/// Whether an annotation of a class, package or module named `fqn` gives the
/// types in it a default nullability under some option.
pub fn is_java_scope_default_fqn(fqn: &str) -> bool {
    JavaNullabilitySettings::default()
        .scope_default_of(fqn)
        .is_some()
}

/// Whether `fqn` is one of JetBrains' collection-mutability annotations.
pub fn is_mutability_annotation_fqn(fqn: &str) -> bool {
    matches!(
        fqn,
        "org.jetbrains.annotations.Unmodifiable" | "org.jetbrains.annotations.UnmodifiableView"
    )
}

/// What the annotation `fqn` says about the nullability of the type it is on,
/// whether or not a compilation reads it. `when` is the constant that
/// `javax.annotation.Nonnull` states. `None` for an annotation that kotlinc
/// doesn't know by name.
pub fn java_nullness_annotation(fqn: &str, when: Option<&str>) -> Option<JavaNullness> {
    Some(match fqn {
        "javax.annotation.Nonnull" => match when {
            None | Some("ALWAYS") => JavaNullness::NonNull,
            Some("MAYBE" | "NEVER") => JavaNullness::Nullable,
            Some("UNKNOWN") => JavaNullness::Unspecified,
            Some(_) => return None,
        },
        "org.jspecify.annotations.NullnessUnspecified"
        | "org.jspecify.nullness.NullnessUnspecified" => JavaNullness::Unspecified,
        "javax.annotation.Nullable"
        | "javax.annotation.CheckForNull"
        | "jakarta.annotation.Nullable"
        | "android.annotation.Nullable"
        | "androidx.annotation.Nullable"
        | "androidx.annotation.RecentlyNullable"
        | "android.support.annotation.Nullable"
        | "org.jetbrains.annotations.Nullable"
        | "org.jspecify.annotations.Nullable"
        | "org.jspecify.nullness.Nullable"
        | "edu.umd.cs.findbugs.annotations.Nullable"
        | "edu.umd.cs.findbugs.annotations.CheckForNull"
        | "edu.umd.cs.findbugs.annotations.PossiblyNull"
        | "org.eclipse.jdt.annotation.Nullable"
        | "org.checkerframework.checker.nullness.qual.Nullable"
        | "org.checkerframework.checker.nullness.compatqual.NullableDecl"
        | "io.reactivex.rxjava3.annotations.Nullable"
        | "io.reactivex.annotations.Nullable"
        | "com.android.annotations.Nullable"
        | super::VERTX_NULLABLE
        | "org.springframework.lang.Nullable" => JavaNullness::Nullable,
        "jakarta.annotation.Nonnull"
        | "android.annotation.NonNull"
        | "androidx.annotation.NonNull"
        | "androidx.annotation.RecentlyNonNull"
        | "android.support.annotation.NonNull"
        | "org.jetbrains.annotations.NotNull"
        | "org.jspecify.annotations.NonNull"
        | "edu.umd.cs.findbugs.annotations.NonNull"
        | "org.eclipse.jdt.annotation.NonNull"
        | "org.checkerframework.checker.nullness.qual.NonNull"
        | "org.checkerframework.checker.nullness.compatqual.NonNullDecl"
        | "io.reactivex.rxjava3.annotations.NonNull"
        | "io.reactivex.annotations.NonNull"
        | "com.android.annotations.NonNull"
        | "org.springframework.lang.NonNull"
        | "lombok.NonNull" => JavaNullness::NonNull,
        _ => return None,
    })
}
