//! tests: J11006 single-static-import-inherited-overload
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9440f2f7c8c04b81
// ===== file: a/Checks.java =====
package a;

public class Checks {
    public static void check(boolean b) {}
    public static void check(String s) {}
    public static <A> void check(A a) {}
}
// ===== file: a/MoreChecks.java =====
package a;

public class MoreChecks extends Checks {
    public static void check(CharSequence s) {}
    public static <A extends Comparable<? super A>> void check(A a) {}
}
// ===== file: Main.java =====
import static a.MoreChecks.check;

// Condition: `import static a.MoreChecks.check` imports every `check` the
// class declares or inherits (JLS 7.5.3), and `MoreChecks`'s own one-argument
// overloads hide none of `Checks`'s, whose signatures differ (JLS 8.4.8), so
// `check(String)` is in scope and more specific than `check(CharSequence)`
// and `<A extends Comparable<? super A>> check(A)` for a `String` argument,
// a generic call's included.
class Main {
    interface Key<M> {}

    <M> M get(Key<M> key) {
        return null;
    }

    void run(Key<String> key) {
        check("x");
        check(get(key));
    }
}
