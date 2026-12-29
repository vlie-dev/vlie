//! verdict: javac 27.0.1.1 reject h=3476e0aaab26a537 compiler.err.not.def.public.cant.access@7:9 compiler.err.not.def.public.cant.access@8:31
// ===== file: a/Owner.java =====
package a;
class Owner { public static int VALUE = 1; }
// ===== file: b/User.java =====
package b;
import a.Owner;
class User { int f() { return Owner.VALUE; } }
                           // ^^^^^ J04006 package-private-type-by-simple-name
