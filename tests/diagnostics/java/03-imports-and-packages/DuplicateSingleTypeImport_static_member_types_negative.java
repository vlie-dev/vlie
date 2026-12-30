//! tests: J03003 two-single-static-imports-of-one-member-type-name
//! verdict: javac 27.0.1.1 accept h=e21898f4eab287bf
// ===== file: x/Flags.java =====
package x;
public class Flags { public static class On {} }
// ===== file: y/Toggles.java =====
package y;
public class Toggles { public static class On {} }
// ===== file: Cfg.java =====
import static x.Flags.On; //~ J50001
import static y.Toggles.On; //~ J50001
class Cfg {}
