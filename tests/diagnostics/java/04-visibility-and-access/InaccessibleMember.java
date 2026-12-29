//! verdict: javac 27.0.1.1 reject h=ed12adead7a0775c compiler.err.report.access@7:32
// ===== file: A.java =====
package p;
public class A { private int secret; }
// ===== file: B.java =====
package p;
class B { int f(A a) { return a.secret; } }
                           // ^^^^^^^^ J04001 private-field-from-another-file
