//! tests: J25021 package-qualified-name
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=4ff9dc563055e231 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@18:22 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@20:22
// ===== file: m/module-info.java =====
module m {
    exports m.api;
}
// ===== file: m/m/internal/I.java =====
package m.internal;

public class I {
    public static class Nested {}
}
// ===== file: m/m/api/A.java =====
package m.api;

public class A {
    public m.internal.I qualified() { return null; }
    //~^ J25021 package-qualified-name
    public m.internal.I.Nested nested() { return null; }
    //~^ J25021 package-qualified-name
}
