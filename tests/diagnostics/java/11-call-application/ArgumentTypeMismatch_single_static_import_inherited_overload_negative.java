//! tests: J11003 single-static-import-inherited-overload
//! expect: none
//! verdict: javac 27.0.1.1 accept h=688810018d7ace63
// ===== file: a/Checks.java =====
package a;

public class Checks {
    public static int check(int i) {
        return i;
    }
}
// ===== file: a/MoreChecks.java =====
package a;

public class MoreChecks extends Checks {
    public static void check(CharSequence s) {}
}
// ===== file: Main.java =====
import static a.MoreChecks.check;

// Condition: `import static a.MoreChecks.check` brings in the inherited
// `check(int)` beside `MoreChecks`'s own one-argument `check(CharSequence)`,
// which has another signature and so hides nothing (JLS 7.5.3, 8.4.8), and
// `check(1)` applies to it.
class Main {
    int run() {
        return check(1);
    }
}
