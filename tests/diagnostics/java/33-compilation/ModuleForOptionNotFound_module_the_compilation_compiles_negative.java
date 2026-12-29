//! tests: J33021 module-the-compilation-compiles
//! source: 27
//! module-source-path: none
//! module-options: :lib --add-exports alpha/p=ALL-UNNAMED
//! expect: none
//! verdict: javac 27.0.1.1 accept h=26247c8621934c6b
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
