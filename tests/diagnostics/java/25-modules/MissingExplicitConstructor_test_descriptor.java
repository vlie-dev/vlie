//! tests: J24010 test-descriptor-exports-package
//! xlint: missing-explicit-ctor
//! verdict: javac 27.0.1.1 accept h=5b0aa271ed788b34 compiler.warn.missing-explicit-ctor@25:8
// ===== file: m/module-info.java =====
// MODULE: :main ->
module m {
    exports p;
}
// ===== file: m/p/A.java =====
// MODULE: :main ->
package p;
public class A {
    public A() {}
}
// ===== file: test/m/module-info.java =====
// MODULE: :test -> :main
module m {
    opens p;
    exports q;
}
// ===== file: test/m/q/BTest.java =====
// MODULE: :test -> :main
package q;

public class BTest {}
//~^ J24010 test-descriptor-exports-package
