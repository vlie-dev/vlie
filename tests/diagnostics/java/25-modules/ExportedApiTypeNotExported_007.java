//! tests: J25021 package-only-opened
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=84cbf42a6a77c563 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@17:22
// ===== file: m/module-info.java =====
module m {
    exports m.api;
    opens m.internal;
}
// ===== file: m/m/internal/I.java =====
package m.internal;

public class I {}
// ===== file: m/m/api/A.java =====
package m.api;

public class A {
    public m.internal.I get() { return null; }
    //~^ J25021 package-only-opened
}
