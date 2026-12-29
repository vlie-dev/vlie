//! tests: J04004 public-nested-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=734d38711b604968
// ===== file: Outer.java =====
package p;
public class Outer { public static class Shown { public static int VALUE = 1; } }
// ===== file: User.java =====
package p;
class User { int f() { return Outer.Shown.VALUE; } }
