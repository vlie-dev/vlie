//! tests: J33021 module-another-compilation-compiles
//! source: 27
//! module-source-path: none
//! module-options: :app --add-exports alpha/p=ALL-UNNAMED
//! compilation: J33021
//! verdict: javac 27.0.1.1 accept h=2991de354cbad661 compiler.warn.module.for.option.not.found@0:0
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
// Build module :lib compiles module alpha; :app's own compilation doesn't
// compile it and has no module path, so javac doesn't observe alpha there.
class Use {
}
