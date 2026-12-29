//! tests: J03003 two-single-static-imports-of-one-method-name
//! verdict: javac 27.0.1.1 accept h=63dc6d66cd952495
// ===== file: m/Math1.java =====
package m;
public class Math1 { public static int abs(int x) { return x; } }
// ===== file: n/Math2.java =====
package n;
public class Math2 { public static int abs(int x) { return x; } }
// ===== file: Use.java =====
import static m.Math1.abs; //~ J50001
import static n.Math2.abs; //~ J50001
class Use {}
