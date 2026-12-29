//! tests: J06005 lombok-val-takes-initializer-type
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8bf94ac8ed89f149
// ===== file: lombok/val.java =====
package lombok;
public @interface val {}
// ===== file: p/Vals.java =====
package p;

import java.util.ArrayList;
import lombok.val;

class Vals {
    int run() {
        val a = "x";
        val b = new ArrayList<String>();
        b.add(a.trim());
        int total = 0;
        for (val s : b) {
            total += s.length();
        }
        return total;
    }
}
