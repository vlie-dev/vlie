//! tests: J24010 test-descriptor-opens-package
//! expect: none
//! xlint: missing-explicit-ctor
//! verdict: javac 27.0.1.1 accept h=319bfe2e7bb6ad0f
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
}
// ===== file: test/m/p/ATest.java =====
// MODULE: :test -> :main
package p;

public class ATest {}
