//! verdict: javac 27.0.1.1 reject h=d644210a22d09266 compiler.err.report.access@16:43
// ===== file: a/Base.java =====
package a;

public class Base<T> {
    protected Base(T value) {}
}
// ===== file: b/Use.java =====
package b;

import a.Base;

public class Use {
    void test() {
        Base<String> anonymousOk = new Base<>("ok") {};
        Base<String> directInaccessible = new Base<>("bad"); //~ J04001
    }
}
