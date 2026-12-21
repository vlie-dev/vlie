// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The shape of javac's command line: which options take their value as the
//! next word, as `com.sun.tools.javac.main.Option` declares them.

/// Whether the javac option `word` takes its value as the next word: an
/// option `Option` gives a separate argument (`hasSeparateArg`), written
/// without `=`. A `--name=value` word carries its value, and an option
/// whose name ends in `:` or `=`, as `-Xlint:` or `-A`, takes it in the same
/// word.
pub fn javac_option_takes_value(word: &str) -> bool {
    if word.starts_with("--") && word.contains('=') {
        return false;
    }
    matches!(
        word,
        "-d" | "-s"
            | "-h"
            | "-cp"
            | "-classpath"
            | "--class-path"
            | "-sourcepath"
            | "--source-path"
            | "--module-source-path"
            | "--module-path"
            | "-p"
            | "--upgrade-module-path"
            | "--system"
            | "--patch-module"
            | "-bootclasspath"
            | "--boot-class-path"
            | "-extdirs"
            | "-endorseddirs"
            | "-processor"
            | "-processorpath"
            | "--processor-path"
            | "--processor-module-path"
            | "-encoding"
            | "-source"
            | "--source"
            | "-target"
            | "--target"
            | "--release"
            | "-profile"
            | "-Xmaxerrs"
            | "-Xmaxwarns"
            | "-Xstdout"
            | "--add-exports"
            | "--add-reads"
            | "--add-opens"
            | "--add-modules"
            | "--limit-modules"
            | "-m"
            | "--module"
            | "--module-version"
            | "--default-module-for-created-files"
            | "--multi-release"
            | "--debug"
            | "--should-stop"
            | "--diags"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_option_takes_the_next_word_unless_its_value_is_in_its_own() {
        assert!(javac_option_takes_value("-d"));
        assert!(javac_option_takes_value("--release"));
        assert!(!javac_option_takes_value("--release=17"));
        assert!(!javac_option_takes_value("-Xlint:all"));
        assert!(!javac_option_takes_value("-Akey=value"));
        assert!(!javac_option_takes_value("-proc:none"));
    }
}
