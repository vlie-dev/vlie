//! verdict: javac 25.0.5 reject h=7eee647bbe5eca4b compiler.err.report.access@7:32
// ===== file: A.java =====
package p;
public class A { private int compute() { return 1; } }
// ===== file: B.java =====
package p;
class B { int f(A a) { return a.compute(); } }
                           // ^^^^^^^^^^^ J04001 private-method-from-another-file
