//! verdict: javac 27.0.1.1 reject h=2d9a6724c89f478e compiler.err.ref.ambiguous@12:17
// ===== file: a/Consts.java =====
package a;
public class Consts { public static int MAX = 1; }
// ===== file: b/Limits.java =====
package b;
public class Limits { public static int MAX = 2; }
// ===== file: Main.java =====
import static a.Consts.MAX;
import static b.Limits.MAX;
class Main {
    int limit = MAX;
    //          ^^^ J06003 field-name-bound-by-two-single-static-imports
}
