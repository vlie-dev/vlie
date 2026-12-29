//! processors: lombok
//! verdict: javac 27.0.1.1 reject h=a53f509bf6b6e4dd compiler.err.cant.assign.val.to.var@15:9
// ===== file: lombok/val.java =====
package lombok;
public @interface val {}
// ===== file: p/Vals.java =====
package p;

import lombok.val;

// Lombok makes a `val` local final.
class Vals {
    void run() {
        val a = 1;
        a = 2;
//~^ J21006 lombok-val-is-final
        int b = 1;
        b = 2;
    }
}
