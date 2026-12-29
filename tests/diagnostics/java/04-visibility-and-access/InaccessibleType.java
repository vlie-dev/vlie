//! verdict: javac 27.0.1.1 reject h=378a7706ecb0a65a compiler.err.not.def.public.cant.access@7:9 compiler.err.not.def.public.cant.access@9:31
// ===== file: a/Owner.java =====
package a;
class Owner { public static int VALUE = 1; }
// ===== file: b/User.java =====
package b;
import a.Owner;
//~^ J04006 import-of-a-package-private-type
class User { int f() { return Owner.VALUE; } }
                           // ^^^^^ J04006 package-private-type-by-simple-name
