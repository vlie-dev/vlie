//! processors: lombok
//! verdict: javac 25.0.5 reject h=8cce061ee64daf4f compiler.err.var.might.already.be.assigned@16:13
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
