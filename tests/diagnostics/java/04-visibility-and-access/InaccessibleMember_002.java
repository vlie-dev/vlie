//! verdict: javac 27.0.1.1 reject h=2c19d9c150232f5f compiler.err.not.def.public.cant.access@7:34
// ===== file: A.java =====
package p;
public class A { int count; }
// ===== file: B.java =====
package q;
class B { int f(p.A a) { return a.count; } }
                             // ^^^^^^^ J04001 package-private-field-from-another-package
