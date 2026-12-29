//! processors: lombok
//! verdict: javac 27.0.1.1 reject h=d10f7f3059dbc595 compiler.err.var.might.already.be.assigned@16:13
// ===== file: lombok/val.java =====
package lombok;
public @interface val {}
// ===== file: p/Loops.java =====
package p;

import java.util.List;
import lombok.val;

// A `val` loop variable is final, as a `final` one is.
class Loops {
    void run(List<String> xs) {
        for (val s : xs) {
            s = "y";
//~^ J21002 lombok-val-loop-variable-is-final
        }
    }
}
