//! verdict: javac 27.0.1.1 reject h=c2fa187739fba280 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@8:31
// ===== file: a/Owner.java =====
package a;
class Owner { public static int VALUE = 1; }
// ===== file: b/User.java =====
package b;
import a.*;
class User { int f() { return Owner.VALUE; } }
                           // ^^^^^ J06001 inaccessible-type-through-on-demand-import
