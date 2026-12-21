//! verdict: javac 25.0.5 reject h=e3068ef6f42c8ffe compiler.err.not.def.public.cant.access@7:9 compiler.err.not.def.public.cant.access@11:16
// ===== file: a/Owner.java =====
package a;
class Owner { public static int VALUE = 1; }
// ===== file: b/User.java =====
package b;
import a.Owner;
class User {
    int f() {
        int local = 5;
        return Owner.VALUE + local;
            // ^^^^^ J04006 package-private-type-by-simple-name
    }
}
