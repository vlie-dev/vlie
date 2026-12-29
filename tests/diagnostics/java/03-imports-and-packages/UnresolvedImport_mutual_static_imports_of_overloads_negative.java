//! tests: J03001 mutual-static-imports-of-overloads
//! expect: none
//! verdict: javac 27.0.1.1 accept h=31c1d1c6db9a2605
// ===== file: a/A.java =====
package a;

import static b.B.helper;

// Condition: `A` and `B` each import the other's overloaded static methods
// by a single-static import, and each overload set takes a parameter type
// the declaring file names through its own imports, so reading either
// import list reads the other file's.
public class A {
    public static void util(String s) {}

    public static void util(Integer i) {}

    void x() {
        helper("");
    }
}
// ===== file: b/B.java =====
package b;

import static a.A.util;

public class B {
    public static void helper(String s) {}

    public static void helper(Object o) {}

    void y() {
        util("");
    }
}
