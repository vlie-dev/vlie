//! tests: J33021 module-the-compilation-compiles
//! source: 25
//! module-source-path: none
//! module-options: :lib --add-exports alpha/p=ALL-UNNAMED
//! expect: none
//! verdict: javac 25.0.5 accept h=cc3e2e3b2e56e186
// ===== file: lib/module-info.java =====
// MODULE: :lib ->
module alpha {
    exports p;
}
// ===== file: lib/p/A.java =====
// MODULE: :lib ->
package p;

public class A {
}
// ===== file: app/Use.java =====
// MODULE: :app ->
// Build module :lib compiles module alpha itself, so its own option names a
// module javac observes; :app passes no option.
class Use {
}
