//! tests: J04001 qualified-field-hidden-by-private-field
//! verdict: javac 27.0.1.1 reject h=daf5ec73297638ff compiler.err.report.access@25:19
// `Mid`'s private `name` hides `Base`'s public one, so `mid.name` from
// another package is javac's access error on the private field, never
// `Base.name` (`Resolve.findField` stops at the first class declaring it).
// ===== file: p/Base.java =====
package p;

public class Base {
    public String name = "base";
}
// ===== file: p/Mid.java =====
package p;

public class Mid extends Base {
    private String name = "mid";
}
// ===== file: q/Use.java =====
package q;

import p.Mid;

class Use {
    int size(Mid mid) {
        return mid.name.length();
        //~^ J04001 qualified-field-hidden-by-private-field
    }
}
