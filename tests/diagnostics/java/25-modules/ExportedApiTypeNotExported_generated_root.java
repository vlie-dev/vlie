//! tests: J25021 type-of-another-root-of-the-compilation
//! xlint: exports
//! module-source-path: none
//! verdict: javac 27.0.1.1 accept h=4a4be6ac507b5e1f compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@18:24 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@20:12
// ===== file: src/main/java/module-info.java =====
module m {
    exports m.api;
}
// ===== file: target/generated-sources/antlr/m/grammar/Base.java =====
package m.grammar;

public class Base {}
// ===== file: src/main/java/m/api/A.java =====
package m.api;

import m.grammar.Base;

public class A extends Base {
    //~^ J25021 type-of-another-root-of-the-compilation
    public Base get() { return null; }
    //~^ J25021 type-of-another-root-of-the-compilation
}
