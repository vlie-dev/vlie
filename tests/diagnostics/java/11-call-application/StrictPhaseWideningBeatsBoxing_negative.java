//! tests: J11006 strict-phase-wins
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e6236bbb5feab409
// JLS 15.12.2.2: phase 1 (strict invocation) admits a widening primitive
// conversion but not boxing, so `f(String, long, long)` applies to
// `(String, int, int)` in phase 1 and its boxing-only sibling
// `f(String, Object, Object)` never competes. JUnit 4's
// `assertEquals(String, long, long)` / `assertEquals(String, Object, Object)`
// pair is the real-world shape.
public class StrictPhaseWideningBeatsBoxing_negative {
    static void f(String s, long a, long b) {}
    static void f(String s, double a, double b) {}
    static void f(String s, Object a, Object b) {}
    static int n() { return 1; }
    void call() { f("x", 5, n()); }
}
