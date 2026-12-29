//! tests: J03003 two-single-static-imports-of-one-field-name
//! verdict: javac 27.0.1.1 accept h=60ab6423d5389445
// ===== file: a/Consts.java =====
package a;
public class Consts { public static int MAX = 1; }
// ===== file: b/Limits.java =====
package b;
public class Limits { public static int MAX = 2; }
// ===== file: Main.java =====
import static a.Consts.MAX; //~ J50001
import static b.Limits.MAX; //~ J50001
class Main {}
