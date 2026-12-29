//! verdict: javac 27.0.1.1 reject h=9cf78c5f992fc3c3 compiler.err.ref.ambiguous@29:9
// ===== file: a/Fn.java =====
package a;

public interface Fn {
    int f(String s);
}
// ===== file: b/Fn.java =====
package b;

public interface Fn {
    int f(Integer i);
}
// ===== file: Dedup.java =====
// Two functional interfaces share the simple name `Fn` but are distinct types.
// The implicitly typed lambda leaves both overloads applicable, and neither
// `a.Fn` nor `b.Fn` is a subtype of the other, so the call is ambiguous
// whichever is declared first.
class Dedup {
    static int m(a.Fn f) {
        return 0;
    }

    static String m(b.Fn f) {
        return "";
    }

    void use() {
        m(v -> 1);
//      ^ J11006 interfaces-of-the-same-simple-name
    }
}
