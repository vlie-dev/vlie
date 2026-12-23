---
artifact: requirements
topic: modules
revised: 2026-12-19
---

# Modules requirements

## REQ-2800

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/vlie-testsuite/tests/layers.rs]

Building the module graph MUST NOT resolve symbols; it reads only each `module-info` CST and each file's `package` declaration.

## REQ-2804

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/vlie-analysis/src/module_graph.rs]

The readability relation MUST hold from every module to itself and from every module to `java.base`.

## REQ-2805

- class: non-functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/vlie-analysis/src/module_graph.rs]

The readability query MUST terminate on a `requires` graph that contains a cycle.

## REQ-2807

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/layers.rs]

The module analysis MUST NOT report a `requires` or `import module` naming a module on the platform-module allowlist as not found.

## REQ-2820

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/vlie-analysis/src/module_graph.rs]

A file interned at workspace bootstrap and a file created later through the change pipeline MUST attribute to the same module when they have the same logical path.

## REQ-2821

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-lsp/tests/it/invalidation.rs]

The module graph MUST be recomputed only when a workspace file is added or removed or a `module-info` or `package` declaration changes.

## REQ-2856

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural

When several `module-info.java` files declare the same module name, the module graph MUST check each source file against the directives of the descriptor under whose root the file lies, while other modules keep reading the one module those descriptors name, because javac compiles a test root that declares its own `module-info.java` as that descriptor's module and reports `missing-explicit-ctor` for a test class only when the test descriptor exports its package.

## REQ-2858

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/layers.rs]

The module graph MUST place a source file in the module whose `module-info.java` the file's compilation holds, wherever the file's directory lies, because javac compiles every source of one compilation into the module its descriptor declares.

checkstyle's ANTLR parser, generated into `target/generated-sources/antlr` and compiled with `src/main/java/module-info.java`, is in module `com.puppycrawl.tools.checkstyle`, so a public class extending its unexported visitor gets javac's `leaks.not.accessible.unexported`; read by directory, the file was in no module and the 245 warnings went unreported.
