// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

/// The language a source file is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Language {
    #[default]
    Unknown,
    Java,
    Kotlin,
    KotlinScript,
    Groovy,
    Scala,
    Clojure,
}

impl Language {
    /// The language of a file whose name ends in `ext`, given without the dot
    /// and compared by case, or [`Self::Unknown`].
    pub fn from_extension(ext: &str) -> Self {
        match ext {
            "java" => Self::Java,
            "kt" => Self::Kotlin,
            "kts" => Self::KotlinScript,
            "groovy" | "gradle" => Self::Groovy,
            "scala" => Self::Scala,
            "clj" | "cljc" | "cljs" => Self::Clojure,
            _ => Self::Unknown,
        }
    }

    /// Whether the language is Kotlin, in a source file or a script.
    pub fn is_kotlin(self) -> bool {
        matches!(self, Self::Kotlin | Self::KotlinScript)
    }
}

/// Whether `path` names a Java module descriptor: its last `/`-separated
/// segment is exactly `module-info.java` (JLS 7.7).
///
/// The file name selects the parser entry point because `module` and the
/// directive words are contextual and can also be identifiers.
pub fn is_java_module_info_path(path: &str) -> bool {
    path.rsplit('/').next() == Some("module-info.java")
}
