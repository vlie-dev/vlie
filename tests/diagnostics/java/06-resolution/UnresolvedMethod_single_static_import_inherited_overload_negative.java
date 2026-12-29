//! tests: J06005 method-on-inherited-static-import-result
//! expect: none
//! verdict: javac 27.0.1.1 accept h=371f5990b05bb27f
// ===== file: a/Checks.java =====
package a;

public class Checks {
    public static class BooleanCheck {
        public void isTrue() {}
    }

    public static BooleanCheck check(boolean b) {
        return new BooleanCheck();
    }
}
// ===== file: a/MoreChecks.java =====
package a;

public class MoreChecks extends Checks {
    public static class ComparableCheck {}

    public static <A extends Comparable<? super A>> ComparableCheck check(A a) {
        return new ComparableCheck();
    }
}
// ===== file: Main.java =====
import static a.MoreChecks.check;

// Condition: `import static a.MoreChecks.check` brings in the inherited
// `check(boolean)` beside `MoreChecks`'s generic one-argument overload, which
// has another signature (JLS 7.5.3, 8.4.8); `check(flag)` takes it in the
// strict phase, before boxing could reach the generic one, so `isTrue` is
// found on its result.
class Main {
    void run(boolean flag) {
        check(flag).isTrue();
    }
}
