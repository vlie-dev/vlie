// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use vlie_core::javac_option_takes_value;

#[test]
fn an_option_takes_the_next_word_unless_its_value_is_in_its_own() {
    assert!(javac_option_takes_value("-d"));
    assert!(javac_option_takes_value("--release"));
    assert!(!javac_option_takes_value("--release=17"));
    assert!(!javac_option_takes_value("-Xlint:all"));
    assert!(!javac_option_takes_value("-Akey=value"));
    assert!(!javac_option_takes_value("-proc:none"));
}

/// The options that `com.sun.tools.javac.main.Option` of JDK 27 declares with
/// a separate argument, each in all its spellings.
#[test]
fn every_option_with_a_separate_argument_takes_the_next_word() {
    for option in "--class-path -classpath -cp --source-path -sourcepath --module-source-path \
         --module-path -p --upgrade-module-path --system --patch-module --boot-class-path \
         -bootclasspath -extdirs -endorseddirs -processor --processor-path -processorpath \
         --processor-module-path -d -s -h -encoding --source -source --target -target --release \
         -profile --default-module-for-created-files -Xmaxerrs -Xmaxwarns -Xstdout --debug \
         --should-stop --diags --add-exports --add-opens --add-reads --module -m --add-modules \
         --limit-modules --module-version --multi-release"
        .split_whitespace()
    {
        assert!(javac_option_takes_value(option), "{option}");
        let joined = format!("{option}=value");
        assert!(!javac_option_takes_value(&joined), "{joined}");
    }
}

/// The options of the same table that take no argument, or take it in their
/// own word, and words that are no option.
#[test]
fn every_other_word_stands_alone() {
    for word in "-g -g:none -g:lines -Xlint -Xlint:all -Xdoclint -Xdoclint:all \
         -Xdoclint/package:a -nowarn -verbose -deprecation -Xbootclasspath/p:a \
         -Xbootclasspath/a:b -Xbootclasspath:c -Djava.ext.dirs=a -Djava.endorsed.dirs=b \
         -proc:full -parameters -implicit:none --enable-preview --disable-line-doc-comments \
         --version -version --full-version -fullversion --help -help -? -A -Akey --help-extra -X \
         --help-lint -J-Xmx1g -moreinfo -Werror -Werror:all -prompt -doe -Xprint -XprintRounds \
         -XprintProcessorInfo -Xprefer:newer -Xpkginfo:always -O -Xjcov -Xplugin:P -Xdiags:compact \
         -XDforcePreview @args A.java d -D -cpp --releases -release --class -encoding=UTF-8"
        .split_whitespace()
    {
        assert!(!javac_option_takes_value(word), "{word}");
    }
    assert!(!javac_option_takes_value(""));
}
