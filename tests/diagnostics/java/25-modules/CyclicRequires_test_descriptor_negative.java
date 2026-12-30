//! tests: J25002 test-descriptor-requires-a-dependent
//! expect: none
//! test-modules: :test
//! verdict: javac 27.0.1.1 reject h=85c95eb718e278d5 compiler.err.cyclic.requires@21:14
// ===== file: x/module-info.java =====
// MODULE: :x -> :main
module x {
    requires m;
    exports xp;
}
// ===== file: x/xp/X.java =====
// MODULE: :x -> :main
package xp;

public class X {
    public p.A a() { return null; }
}
// ===== file: test/m/module-info.java =====
// MODULE: :test -> :main, :x
module m {
    requires x;
    opens p;
}
// ===== file: test/m/p/ATest.java =====
// MODULE: :test -> :main, :x
package p;

class ATest {
    xp.X x;
}
// ===== file: m/p/A.java =====
// MODULE: :main ->
package p;

public class A {}
// ===== file: m/module-info.java =====
// MODULE: :main ->
module m {
    exports p;
}
