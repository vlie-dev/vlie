// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How kotlinc splits its command line into arguments and their values,
//! whatever reads them.

/// One argument of a kotlinc command line.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct KotlincArgument<'a> {
    /// The name of the argument, such as `-language-version`. Internal
    /// feature switches use `-XXLanguage` in both supported spellings.
    pub flag: &'a str,
    /// What follows `=` (or `:` for an internal feature switch), or else the
    /// next word where the argument takes a value. `None` for a bare switch
    /// and for a value that is missing.
    pub value: Option<&'a str>,
}

impl KotlincArgument<'_> {
    /// The value of a boolean switch. Its bare form means `true`; malformed
    /// values are not settings. Value-free feature opt-ins use their own rule.
    pub fn switch_value(&self) -> Option<bool> {
        match self.value {
            None | Some("true") => Some(true),
            Some("false") => Some(false),
            Some(_) => None,
        }
    }
}

/// The arguments that the words `args` give kotlinc, in order.
///
/// An argument that takes a value without an `=` consumes the next word,
/// whatever that word is. A `--` in the place of an argument makes each word
/// after it a source path, and none of those is given. The internal language
/// feature argument takes a signed name after `:` or in the next word. An
/// `=` in that name isn't a value separator.
pub fn kotlinc_arguments<S: AsRef<str>>(
    args: &[S],
) -> impl std::iter::FusedIterator<Item = KotlincArgument<'_>> {
    let mut words = args.iter().map(AsRef::as_ref);
    std::iter::from_fn(move || {
        let word = words.next().filter(|&word| word != "--")?;
        if let Some(value) = word.strip_prefix("-XXLanguage:") {
            return Some(KotlincArgument {
                flag: "-XXLanguage",
                value: Some(value),
            });
        }
        if word.starts_with("-XXLanguage=") {
            // kotlinc rejects this spelling, even though its split-form
            // warning recommends it. It is not a feature setting.
            return Some(KotlincArgument {
                flag: word,
                value: None,
            });
        }
        Some(match word.split_once('=') {
            Some((flag, value)) => KotlincArgument {
                flag,
                value: Some(value),
            },
            None => KotlincArgument {
                flag: word,
                value: if takes_value(word) {
                    words.next()
                } else {
                    None
                },
            },
        })
    })
    .fuse()
}

/// Whether the kotlinc argument `flag` takes a value, so that it isn't a
/// switch.
fn takes_value(flag: &str) -> bool {
    VALUE_ARGUMENTS.binary_search(&flag).is_ok()
}

/// The arguments of kotlinc for the JVM that take a value, with their short
/// and deprecated names, of the releases from 2.1 to 2.5.
const VALUE_ARGUMENTS: &[&str] = &[
    "-P",
    "-XXLanguage",
    "-XXdump-model",
    "-XXexplicit-return-types",
    "-Xabi-stability",
    "-Xadd-modules",
    "-Xannotation-default-target",
    "-Xassertions",
    "-Xbackend-threads",
    "-Xbuild-file",
    "-Xcommon-fragments-metadata-destination",
    "-Xcommon-sources",
    "-Xcompiler-plugin",
    "-Xcompiler-plugin-order",
    "-Xdefault-script-extension",
    "-Xdisable-ir-checkers",
    "-Xdisable-phases",
    "-Xdump-directory",
    "-Xdump-fqname",
    "-Xdump-perf",
    "-Xenable-additional-ir-checkers",
    "-Xescaping-functions",
    "-Xexplicit-api",
    "-Xfragment-dependency",
    "-Xfragment-friend-dependency",
    "-Xfragment-incremental-classpath",
    "-Xfragment-refines",
    "-Xfragment-sources",
    "-Xfragments",
    "-Xfriend-paths",
    "-Xheader-mode-type",
    "-Xignored-annotations-for-bridges",
    "-Xintellij-plugin-root",
    "-Xjava-package-prefix",
    "-Xjava-source-roots",
    "-Xjavac-arguments",
    "-Xjdk-release",
    "-Xjspecify-annotations",
    "-Xjsr305",
    "-Xjsr305-annotations",
    "-Xjvm-default",
    "-Xklib",
    "-Xlambdas",
    "-Xmetadata-version",
    "-Xmodule-path",
    "-Xname-based-destructuring",
    "-Xnullability-annotations",
    "-Xopt-in",
    "-Xphases-to-dump",
    "-Xphases-to-dump-after",
    "-Xphases-to-dump-before",
    "-Xphases-to-validate",
    "-Xphases-to-validate-after",
    "-Xphases-to-validate-before",
    "-Xplugin",
    "-Xprofile",
    "-Xreturn-value-checker",
    "-Xsam-conversions",
    "-Xscript-resolver-environment",
    "-Xserialize-ir",
    "-Xstring-concat",
    "-Xsupport-compatqual-checker-framework-annotations",
    "-Xsuppress-warning",
    "-Xverbose-phases",
    "-Xverify-ir",
    "-Xwarning-level",
    "-Xwhen-expressions",
    "-api-version",
    "-classpath",
    "-cp",
    "-d",
    "-e",
    "-expression",
    "-jdk-home",
    "-jvm-default",
    "-jvm-target",
    "-kotlin-home",
    "-language-version",
    "-module",
    "-module-name",
    "-opt-in",
    "-script-templates",
];
