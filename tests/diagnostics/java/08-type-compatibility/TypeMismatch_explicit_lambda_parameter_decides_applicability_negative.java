//! tests: J08001 explicit-lambda-parameter-decides-applicability
//! expect: none
//! verdict: javac 27.0.1.1 accept h=eba31212ec8c9c86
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
// An explicitly typed lambda is pertinent to applicability, so its declared
// parameter type rules out the overload whose function type takes another:
// `(Integer i) -> i` applies only to `m(b.Fn)`, a `String`, and
// `(String x) -> x.length()` only to `m(a.Fn)`, an `int`, whichever overload is
// declared first (JLS 15.12.2.1, 15.27.3).
class Dedup {
    static int m(a.Fn f) {
        return 0;
    }

    static String m(b.Fn f) {
        return "";
    }

    void use() {
        String s = m((Integer i) -> i);
        int t = m((String x) -> x.length());
    }
}
