//! verdict: javac 27.0.1.1 reject h=bd43ee918b487dee compiler.err.not.def.public.cant.access@7:32
// ===== file: a/Owner.java =====
package a;
class Owner { public static int VALUE = 1; }
// ===== file: b/User.java =====
package b;
class User { int f() { return a.Owner.VALUE; } }
                             //^^^^^^ J04006 package-private-type-in-qualified-chain
