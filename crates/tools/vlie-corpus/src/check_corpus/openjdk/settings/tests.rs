// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The models that trees' make files give.

use std::path::Path;

use super::super::{model, units};
use super::*;

fn write(path: &Path) {
    write_text(path, "class A {}");
}

fn write_text(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The model of the tree at `tree` with its make files read for `os`.
fn modeled(tree: &Path, feature: u8, os: Os, image: &[&str]) -> vlie_sync_dispatch::ProjectConfig {
    let image: Vec<String> = image.iter().map(|m| (*m).to_string()).collect();
    let mut units = units(tree, feature, os, &image);
    read_build_settings(&mut units, tree, feature, os).unwrap();
    model(&units, tree, feature, &tree.join("jdk")).unwrap()
}

fn args(module: &vlie_sync_dispatch::ModuleConfig) -> Vec<String> {
    module.compilations[0]
        .java_compiler_args
        .clone()
        .unwrap_or_default()
}

/// The `--add-*` and `--enable-preview` options after `--patch-module`.
fn options(module: &vlie_sync_dispatch::ModuleConfig) -> Vec<String> {
    args(module).split_off(2)
}

const SHARED_FIXTURE: &str = r#"
# Module specific build settings
java.base_ADD_JAVAC_FLAGS += -Xdoclint:all/protected '-Xdoclint/package:java.*,javax.*'
java.base_EXCLUDE_FILES += \
  $(TOPDIR)/src/java.base/share/classes/jdk/internal/module/ModuleLoaderMap.java
java.base_EXCLUDES += java/lang/doc-files
ifeq ($(call isTargetOs, solaris), false)
  java.base_EXCLUDE_FILES += \
      SolarisSystem.java \
      #
endif
ifeq ($(call isTargetOs, solaris macosx aix), false)
  java.base_EXCLUDE_FILES += sun/nio/fs/PollingWatchService.java
else
  java.base_EXCLUDES += not/on/linux
endif
ifdef BUILD_HEADLESS_ONLY
  java.base_EXCLUDES += sun/applet
endif

jdk.internal.vm.compiler_ADD_JAVAC_FLAGS += -parameters -XDstringConcat=inline \
    --add-exports jdk.internal.vm.ci/jdk.vm.ci.code=jdk.internal.vm.compiler \
    --add-exports=jdk.internal.vm.ci/jdk.vm.ci.meta=jdk.internal.vm.compiler,jdk.aot \
    --add-reads jdk.internal.vm.compiler=ALL-UNNAMED \
    --add-exports $(UNKNOWN) --enable-preview $(DISABLE_WARNINGS),-overrides \
    #
jdk.internal.vm.compiler_EXCLUDES += \
    org.graalvm.compiler.processor \
    org.graalvm.compiler.core.test \
    #

$(eval $(call SetupJavaCompilation, $(MODULE), \
    SETUP := GENERATE_JDKBYTECODE, \
))
"#;

/// Up to JDK 16 every module's options and exclusions are in
/// `CompileJavaModules.gmk`, under its name.
#[test]
fn a_shared_make_file_gives_each_module_its_options_and_exclusions() {
    let tree = tempfile::tempdir().unwrap();
    let src = tree.path().join("src");
    write_text(
        &tree.path().join("make/CompileJavaModules.gmk"),
        SHARED_FIXTURE,
    );
    write(&src.join("java.base/share/classes/A.java"));
    write(&src.join("jdk.internal.vm.compiler/share/classes/B.java"));

    let config = modeled(
        tree.path(),
        11,
        Os::Linux,
        &["java.base", "jdk.internal.vm.compiler"],
    );

    let base = &config.modules[0];
    assert!(options(base).is_empty(), "{:?}", options(base));
    assert_eq!(
        base.source_roots[0].excludes,
        [
            "module-info.java",
            "**/snippet-files/**",
            "java/lang/doc-files/**",
            "jdk/internal/module/ModuleLoaderMap.java",
            "**/*SolarisSystem.java",
            "**/*sun/nio/fs/PollingWatchService.java",
        ]
    );
    let compiler = &config.modules[1];
    assert_eq!(
        options(compiler),
        [
            "--add-exports",
            "jdk.internal.vm.ci/jdk.vm.ci.code=jdk.internal.vm.compiler",
            "--add-exports",
            "jdk.internal.vm.ci/jdk.vm.ci.meta=jdk.internal.vm.compiler,jdk.aot",
            "--add-reads",
            "jdk.internal.vm.compiler=ALL-UNNAMED",
            "--enable-preview",
        ]
    );
    assert_eq!(
        compiler.source_roots[0].excludes[2..],
        [
            "org.graalvm.compiler.processor/**",
            "org.graalvm.compiler.core.test/**",
        ]
    );

    let mac = modeled(tree.path(), 11, Os::Macos, &["java.base"]);
    let excludes = &mac.modules[0].source_roots[0].excludes;
    assert!(excludes.iter().any(|e| e == "not/on/linux/**"));
    assert!(!excludes.iter().any(|e| e.contains("PollingWatchService")));
}

const MODULE_FIXTURE: &str = r#"
DOCLINT += -Xdoclint:all/protected
JAVAC_FLAGS += -XDstringConcat=inline \
    --add-exports java.base/jdk.internal.misc=java.desktop
SCTP_IMPL_CLASSES = \
    $(TOPDIR)/src/java.desktop/unix/classes/sctp/Impl.java

EXCLUDE_FILES += .template
EXCLUDE_FILES += $(TOPDIR)/src/java.desktop/unix/classes/Generated.java
ifeq ($(call isTargetOs, macosx), true)
  EXCLUDES += \
      sun/awt/X11 \
      #
  EXCLUDE_FILES += \
      $(wildcard $(TOPDIR)/src/java.desktop/unix/classes/sun/awt/*.java) \
      $(SCTP_IMPL_CLASSES) \
      #
else
  EXCLUDE_FILES += sun/awt/X11/XArc.java
endif
ifeq ($(call isTargetOsType, unix), true)
  ifeq ($(call isTargetOs, macosx aix), false)
    EXCLUDE_FILES += $(TOPDIR)/src/java.desktop/share/classes/Unused.java
  endif
endif
"#;

/// From JDK 17 each module has a `Java.gmk` of its own, whose conditions
/// follow the target operating system, and a file it leaves out of one
/// root hides no file of a later one.
#[test]
fn a_module_make_file_gives_its_module_options_and_exclusions() {
    let tree = tempfile::tempdir().unwrap();
    let src = tree.path().join("src/java.desktop");
    write_text(
        &tree.path().join("make/modules/java.desktop/Java.gmk"),
        MODULE_FIXTURE,
    );
    write(&src.join("unix/classes/Generated.java"));
    write(&src.join("share/classes/Generated.java"));
    write(&src.join("unix/classes/Unused.java"));
    write(&src.join("unix/classes/sun/awt/X11/XArc.java"));
    write(&src.join("share/classes/Unused.java"));
    write(&src.join("share/classes/sun/awt/X11/XArc.java"));
    write(&tree.path().join("src/java.base/share/classes/A.java"));
    let image = ["java.base", "java.desktop"];

    let config = modeled(tree.path(), 25, Os::Linux, &image);

    assert_eq!(args(&config.modules[0]).len(), 2);
    let desktop = &config.modules[1];
    assert_eq!(
        options(desktop),
        ["--add-exports", "java.base/jdk.internal.misc=java.desktop"]
    );
    let unix = &desktop.source_roots[0];
    let share = &desktop.source_roots[1];
    assert_eq!(
        unix.excludes[2..],
        [
            "**/*.template",
            "Generated.java",
            "**/*sun/awt/X11/XArc.java"
        ]
    );
    // `unix`'s `Generated.java` is left out, so `share`'s is compiled;
    // `unix`'s `Unused.java` is compiled and hides `share`'s, which the
    // make file leaves out too.
    assert_eq!(
        share.excludes[2..],
        ["**/*.template", "**/*sun/awt/X11/XArc.java", "Unused.java",]
    );

    let mac = modeled(tree.path(), 25, Os::Macos, &image);
    // A directory is left out of every root.
    let share = &mac.modules[1].source_roots[1];
    assert!(share.excludes.iter().any(|e| e == "sun/awt/X11/**"));
    let unix = &mac.modules[1].source_roots[0];
    assert!(unix.excludes.iter().any(|e| e == "sun/awt/*.java"));
    assert!(unix.excludes.iter().any(|e| e == "sctp/Impl.java"));
}

/// A tree from JDK 9 on without its make files has no model, so its
/// modules are never compiled without the options their build passes.
#[test]
fn a_tree_without_make_files_is_an_error() {
    let tree = tempfile::tempdir().unwrap();
    write(&tree.path().join("src/java.base/share/classes/A.java"));
    let image = ["java.base".to_string()];
    for feature in [11, 25] {
        let mut units = units(tree.path(), feature, Os::Linux, &image);
        assert!(read_build_settings(&mut units, tree.path(), feature, Os::Linux).is_err());
    }
}

/// An unexpanded reference is left out whole, so no word of its
/// arguments becomes an exclusion or an option.
#[test]
fn an_expression_only_make_can_expand_is_skipped_whole() {
    let tree = tempfile::tempdir().unwrap();
    write_text(
        &tree.path().join("make/modules/java.base/Java.gmk"),
        r#"
EXCLUDE_FILES += $(filter-out A.java, B.java C.java) D.java
EXCLUDES += ${addprefix p/, q r} $(addprefix $(UNKNOWN), s (t) u) kept
JAVAC_FLAGS += --add-exports $(call Exports, a b) --add-reads=$(call Reads, --enable-preview x) \
    --add-reads java.base=ALL-UNNAMED
"#,
    );
    write(&tree.path().join("src/java.base/share/classes/A.java"));

    let config = modeled(tree.path(), 25, Os::Linux, &["java.base"]);

    let module = &config.modules[0];
    assert_eq!(options(module), ["--add-reads", "java.base=ALL-UNNAMED"]);
    assert_eq!(
        module.source_roots[0].excludes[2..],
        ["kept/**", "**/*D.java"]
    );
}

/// From JDK 17 a `make/modules` with no module's `Java.gmk` is a tree
/// without its make files, and one that can't be read is an error.
#[test]
fn a_module_make_directory_without_readable_files_is_an_error() {
    let tree = tempfile::tempdir().unwrap();
    write(&tree.path().join("src/java.base/share/classes/A.java"));
    let image = ["java.base".to_string()];
    let read = || {
        let mut units = units(tree.path(), 25, Os::Linux, &image);
        read_build_settings(&mut units, tree.path(), 25, Os::Linux)
    };
    let modules = tree.path().join("make/modules");

    std::fs::create_dir_all(&modules).unwrap();
    assert!(read().is_err());
    std::fs::create_dir_all(modules.join("java.base")).unwrap();
    assert!(read().is_err());

    // Another module's file is enough: `java.base` has nothing to add.
    write_text(&modules.join("java.desktop/Java.gmk"), "");
    assert!(read().is_ok());
    std::fs::create_dir_all(modules.join("java.base/Java.gmk")).unwrap();
    assert!(read().is_err());
}
