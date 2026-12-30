//! expect: none
//! test-modules: :test
//! verdict: javac 27.0.1.1 accept h=7bf14d142ba0f5ac
// ===== file: a/module-info.java =====
// MODULE: :main ->
// A test source root carrying its own `module-info.java` that repeats the
// main source root's module name describes one module in two places — the
// build patches the two together at test-compile time — so a package shared
// between them is not a split package.
module a { exports p; }
// ===== file: a/p/A.java =====
// MODULE: :main ->
package p; public class A {}
// ===== file: test/a/module-info.java =====
// MODULE: :test -> :main
module a { exports p; }
// ===== file: test/a/p/ATest.java =====
// MODULE: :test -> :main
package p; public class ATest {}
