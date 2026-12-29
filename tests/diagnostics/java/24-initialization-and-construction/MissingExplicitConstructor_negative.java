//! tests: J24010 constructor-declared-or-not-visible
//! expect: none
//! xlint: missing-explicit-ctor
//! verdict: javac 27.0.1.1 accept h=78041fae63a4e51a
// ===== file: m/module-info.java =====
module m {
    exports q;
}
// ===== file: m/q/Out.java =====
package q;

public class Out {
    public Out() {}
    private static class Hidden {}
    static class Package {}
    public enum Kind { A }
    public record Pair() {}
    void m() {
        class Local {}
    }
}

class Internal {
    public static class Inner {}
}
