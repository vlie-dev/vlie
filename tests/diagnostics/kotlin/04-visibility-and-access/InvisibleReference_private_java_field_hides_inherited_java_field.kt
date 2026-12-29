//! tests: K04002 private-java-field-hides-inherited-java-field
//! verdict: kotlinc 2.4.20 reject h=562689cdc6551af1 INVISIBLE_REFERENCE@24:15 INVISIBLE_REFERENCE@30:17
// ===== file: p/BaseF.java =====
package p;

public class BaseF {
    public String x = "base";
}
// ===== file: p/DerF.java =====
package p;

public class DerF extends BaseF {
    private int x = 1;
}
// ===== file: q/Use.kt =====
package q

import p.DerF

// A declared Java instance field still hides an inherited Java field of the
// same name regardless of visibility (matching kotlinc's
// JavaClassUseSiteMemberScope.collectProperties).
fun explicit(d: DerF) {
    val v = d.x
//            ^ K04002
}

class Sub : DerF() {
    fun bare() {
        val v = x
//              ^ K04002
    }
}
