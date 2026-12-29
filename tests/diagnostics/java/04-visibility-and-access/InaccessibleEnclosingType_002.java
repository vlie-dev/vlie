//! verdict: javac 27.0.1.1 reject h=2844735ac2942e8e compiler.err.not.def.public.cant.access@8:36
// ===== file: Outer.java =====
package a;
public class Outer { static class Pkg { public static int V = 1; } }
// ===== file: User.java =====
package b;
import a.Outer;
class User { int f() { return Outer.Pkg.V; } }
                           // ^^^^^^^^^ J04004 package-private-nested-class-from-another-package
