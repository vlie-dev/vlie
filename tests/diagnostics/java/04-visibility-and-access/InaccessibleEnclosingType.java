//! verdict: javac 27.0.1.1 reject h=8d9ae50c2c278ec9 compiler.err.report.access@7:36
// ===== file: Outer.java =====
package p;
public class Outer { private static class Hidden { public static int VALUE = 1; } }
// ===== file: User.java =====
package p;
class User { int f() { return Outer.Hidden.VALUE; } }
                           // ^^^^^^^^^^^^ J04004 private-nested-class
