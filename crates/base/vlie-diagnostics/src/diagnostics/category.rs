// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Diagnostic themes, the `MM` in a `J<MM><NNN>` or `K<MM><NNN>` code.
//!
//! A theme is the group a user turns on or off as one decision, so it holds
//! either compiler rules or advice and never both (ADR-0399). Themes `00` to
//! `39` hold the diagnostics that mirror a javac or kotlinc error or warning;
//! themes from `40` up hold advice, one subject each. A theme groups by
//! subject, never by the stage that detects it (REQ-3413), and a number means
//! the same theme in Java and Kotlin (REQ-4001).

use smol_str::SmolStr;

use vlie_core::Language;

/// Whether a theme mirrors the compilers or gives advice (ADR-0399).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ThemeKind {
    /// Mirrors a javac or kotlinc error or warning; numbered `00` to `39`.
    CompilerRule,
    /// Advice no compiler gives; numbered from `40` up.
    Advisory,
}

macro_rules! themes {
    ($( $variant:ident = $mm:literal, $slug:literal, $kind:ident, [$($lang:ident),+]; )*) => {
        /// A diagnostic theme. Every unit variant but `Internal` has an `MM`;
        /// `Internal` and `Custom` aren't part of the user-facing catalog.
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Category {
            $( #[doc = concat!("Theme `", stringify!($mm), "`, `", $slug, "`.")] $variant, )*
            /// Codes for Vlie's own failures, not the user's code, the `90`
            /// to `99` band: a caught panic and an exceeded depth limit.
            /// They have no reference page and no gold theme.
            Internal,
            /// A category a Starlark rule pack declares for itself, such as
            /// `"spring"` (#296). No built-in diagnostic has it.
            Custom(SmolStr),
        }

        impl Category {
            /// Every numbered theme, in `MM` order.
            pub const ALL: &'static [Category] = &[ $( Category::$variant, )* ];

            /// The theme's two-digit number, or `None` for `Internal` and
            /// `Custom`.
            fn as_mm(&self) -> Option<u8> {
                match self {
                    $( Category::$variant => Some($mm), )*
                    Category::Internal | Category::Custom(_) => None,
                }
            }

            /// The theme numbered `mm`, or [`Category::Internal`] for the `90`
            /// to `99` band.
            ///
            /// # Panics
            ///
            /// Panics where no theme has that number. Every caller runs it at
            /// compile time, so such a number fails the build.
            const fn numbered(mm: u8) -> Category {
                match mm {
                    $( $mm => Category::$variant, )*
                    90..=99 => Category::Internal,
                    _ => panic!("no theme has this number"),
                }
            }

            /// The kebab-case slug used in `.vlie.toml` and gold-test folder
            /// names, such as `class-kind-semantics`. `None` for `Internal`
            /// and `Custom`.
            pub fn slug(&self) -> Option<&'static str> {
                match self {
                    $( Category::$variant => Some($slug), )*
                    Category::Internal | Category::Custom(_) => None,
                }
            }

            /// The theme whose [`Self::slug`] is `slug`, used to read a
            /// `.vlie.toml` `[lint.categories]` key. Never `Internal` or
            /// `Custom`.
            pub fn from_slug(slug: &str) -> Option<Category> {
                match slug {
                    $( $slug => Some(Category::$variant), )*
                    _ => None,
                }
            }

            /// Whether the theme mirrors the compilers or gives advice.
            /// `None` for `Internal` and `Custom`.
            pub(crate) fn kind(&self) -> Option<ThemeKind> {
                match self {
                    $( Category::$variant => Some(ThemeKind::$kind), )*
                    Category::Internal | Category::Custom(_) => None,
                }
            }

            /// The languages that may have diagnostics in this theme. A
            /// number one language lacks stays unused in it (ADR-0399).
            pub fn languages(&self) -> &'static [Language] {
                match self {
                    $( Category::$variant => &[$(Language::$lang),+], )*
                    Category::Internal | Category::Custom(_) => &[],
                }
            }
        }
    };
}

themes! {
    Lexical = 0, "lexical", CompilerRule, [Java, Kotlin];
    Syntax = 1, "syntax", CompilerRule, [Java, Kotlin];
    ModifiersAndDeclaration = 2, "modifiers-and-declaration", CompilerRule, [Java, Kotlin];
    ImportsAndPackages = 3, "imports-and-packages", CompilerRule, [Java, Kotlin];
    VisibilityAndAccess = 4, "visibility-and-access", CompilerRule, [Java, Kotlin];
    RedeclarationAndConflicts = 5, "redeclaration-and-conflicts", CompilerRule, [Java, Kotlin];
    Resolution = 6, "resolution", CompilerRule, [Java, Kotlin];
    ContextAndReceivers = 7, "context-and-receivers", CompilerRule, [Java, Kotlin];
    TypeCompatibility = 8, "type-compatibility", CompilerRule, [Java, Kotlin];
    GenericsAndTypeArguments = 9, "generics-and-type-arguments", CompilerRule, [Java, Kotlin];
    TypeInference = 10, "type-inference", CompilerRule, [Java, Kotlin];
    CallApplication = 11, "call-application", CompilerRule, [Java, Kotlin];
    Nullability = 12, "nullability", CompilerRule, [Java, Kotlin];
    OverridingAndInheritance = 13, "overriding-and-inheritance", CompilerRule, [Java, Kotlin];
    ClassKindSemantics = 14, "class-kind-semantics", CompilerRule, [Java, Kotlin];
    Annotations = 15, "annotations", CompilerRule, [Java, Kotlin];
    Delegation = 16, "delegation", CompilerRule, [Kotlin];
    SmartCasts = 17, "smart-casts", CompilerRule, [Kotlin];
    OperatorsAndConventions = 18, "operators-and-conventions", CompilerRule, [Kotlin];
    ControlFlowJumps = 19, "control-flow-jumps", CompilerRule, [Java, Kotlin];
    ReachabilityAndReturns = 20, "reachability-and-returns", CompilerRule, [Java, Kotlin];
    DefiniteAssignmentAndFinality = 21, "definite-assignment-and-finality", CompilerRule, [Java, Kotlin];
    Exhaustiveness = 22, "exhaustiveness", CompilerRule, [Java, Kotlin];
    Exceptions = 23, "exceptions", CompilerRule, [Java, Kotlin];
    InitializationAndConstruction = 24, "initialization-and-construction", CompilerRule, [Java, Kotlin];
    Modules = 25, "modules", CompilerRule, [Java];
    ExpectActual = 26, "expect-actual", CompilerRule, [Kotlin];
    VersionGates = 27, "version-gates", CompilerRule, [Java, Kotlin];
    DocumentationCommentSyntax = 28, "documentation-comment-syntax", CompilerRule, [Java];
    UnusedAndRedundantCodeWarnings = 29, "unused-and-redundant-code-warnings", CompilerRule, [Java, Kotlin];
    DeprecationAndOptIn = 30, "deprecation-and-opt-in", CompilerRule, [Java, Kotlin];
    SerializationRules = 31, "serialization-rules", CompilerRule, [Java];
    SuspiciousConstructWarnings = 32, "suspicious-construct-warnings", CompilerRule, [Java, Kotlin];
    Compilation = 33, "compilation", CompilerRule, [Java];
    EqualityAndComparison = 40, "equality-and-comparison", Advisory, [Java, Kotlin];
    NumericPitfalls = 41, "numeric-pitfalls", Advisory, [Java, Kotlin];
    StringsFormatsAndPatterns = 42, "strings-formats-and-patterns", Advisory, [Java, Kotlin];
    CollectionsArraysAndOptionals = 43, "collections-arrays-and-optionals", Advisory, [Java, Kotlin];
    ControlFlowAndConditions = 44, "control-flow-and-conditions", Advisory, [Java, Kotlin];
    IgnoredResultsAndApiMisuse = 45, "ignored-results-and-api-misuse", Advisory, [Java, Kotlin];
    Nullness = 46, "nullness", Advisory, [Java, Kotlin];
    ShadowingAndHiding = 47, "shadowing-and-hiding", Advisory, [Java, Kotlin];
    InheritanceAndInitializationOrder = 48, "inheritance-and-initialization-order", Advisory, [Java, Kotlin];
    ExceptionHandling = 49, "exception-handling", Advisory, [Java];
    UnusedCode = 50, "unused-code", Advisory, [Java, Kotlin];
    RedundantDeclarations = 51, "redundant-declarations", Advisory, [Java, Kotlin];
    RedundantSyntaxAndQualifiers = 52, "redundant-syntax-and-qualifiers", Advisory, [Java, Kotlin];
    SimplifiableExpressions = 53, "simplifiable-expressions", Advisory, [Java, Kotlin];
    SimplifiableLibraryCalls = 54, "simplifiable-library-calls", Advisory, [Java, Kotlin];
    NamingConventions = 60, "naming-conventions", Advisory, [Java, Kotlin];
    FormattingAndDeclarationStyle = 61, "formatting-and-declaration-style", Advisory, [Java, Kotlin];
    DiscouragedConstructs = 62, "discouraged-constructs", Advisory, [Java];
    IdiomaticAlternatives = 63, "idiomatic-alternatives", Advisory, [Java, Kotlin];
    IdiomaticLibraryCalls = 64, "idiomatic-library-calls", Advisory, [Kotlin];
    Performance = 70, "performance", Advisory, [Java, Kotlin];
    Concurrency = 71, "concurrency", Advisory, [Java, Kotlin];
    Resources = 72, "resources", Advisory, [Java, Kotlin];
    Serialization = 73, "serialization", Advisory, [Java, Kotlin];
    Security = 74, "security", Advisory, [Java];
    LegacyApiMigration = 80, "legacy-api-migration", Advisory, [Java, Kotlin];
    PlatformAndApiUsage = 81, "platform-and-api-usage", Advisory, [Java];
    DocumentationComments = 82, "documentation-comments", Advisory, [Java, Kotlin];
    Design = 83, "design", Advisory, [Java, Kotlin];
}

impl Category {
    /// The theme that the two digits after `code`'s language letter name, which
    /// is the one the code was filed under (REQ-3416).
    ///
    /// # Panics
    ///
    /// Panics on a code of another form than a letter and five digits, or
    /// whose first two digits name no theme. The descriptor table calls it at
    /// compile time, so such a code fails the build.
    const fn of_code(code: &str) -> Category {
        let [
            b'J' | b'K',
            tens @ b'0'..=b'9',
            ones @ b'0'..=b'9',
            b'0'..=b'9',
            b'0'..=b'9',
            b'0'..=b'9',
        ] = code.as_bytes()
        else {
            panic!("a diagnostic code is J or K and five digits");
        };
        Self::numbered((*tens - b'0') * 10 + (*ones - b'0'))
    }

    /// The reference and gold-test directory name, `MM-slug`, such as
    /// `14-class-kind-semantics`. `None` for `Internal` and `Custom`.
    pub fn dir_name(&self) -> Option<String> {
        Some(format!("{:02}-{}", self.as_mm()?, self.slug()?))
    }
}

/// A built-in diagnostic's assigned code and its current theme. Assigning a
/// different theme changes the category used for configuration and never
/// the identifier used in configuration or suppression (REQ-3416).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DiagnosticIdentity {
    code: &'static str,
    theme: Category,
}

impl DiagnosticIdentity {
    /// Assigns a diagnostic's initial theme from its stable code.
    ///
    /// # Panics
    ///
    /// Panics if the code is malformed or names an undefined theme. The
    /// built-in descriptor table constructs the initial identity at compile
    /// time, so such a declaration fails the build.
    #[inline]
    pub const fn assigned(code: &'static str) -> Self {
        Self {
            code,
            theme: Category::of_code(code),
        }
    }

    /// Assigns a new current theme while retaining the original code.
    #[inline]
    pub fn with_theme(mut self, theme: Category) -> Self {
        self.theme = theme;
        self
    }

    /// The stable machine-readable identifier of the diagnostic.
    #[inline]
    pub const fn code(&self) -> &'static str {
        self.code
    }

    /// The current configuration theme of the diagnostic.
    #[inline]
    pub fn theme(self) -> Category {
        self.theme
    }
}
