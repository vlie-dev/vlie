//! tests: K04002 invisible-java-field-without-getter
//! verdict: kotlinc 2.4.20 reject h=2c98a5fbea20ecfd INVISIBLE_REFERENCE@24:7 INVISIBLE_REFERENCE@25:15 INVISIBLE_REFERENCE@26:7 INVISIBLE_REFERENCE@27:15
// ===== file: p/Beans.java =====
package p;

public class Beans {
    public static class WriteOnly {
        private String name;
        public void setName(String n) { name = n; }
    }
    public static class HiddenGetter {
        private String name;
        private String getName() { return name; }
        public void setName(String n) { name = n; }
    }
}
// ===== file: q/Use.kt =====
package q

import p.Beans.*

// A setter alone makes no property, and neither does a getter that is hidden.
fun use(w: WriteOnly, h: HiddenGetter) {
    w.name = "y" //~ K04002
    println(w.name) //~ K04002
    h.name = "y" //~ K04002
    println(h.name) //~ K04002
}
