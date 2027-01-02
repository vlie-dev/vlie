//! tests: K21002 java-property-undecided-compound
//! verdict: kotlinc 2.5.0 reject h=18d13dc498f059a0 NONE_APPLICABLE@19:11 VAL_REASSIGNMENT@24:7
// ===== file: p/ReadOnlyBeans.java =====
package p;

public class ReadOnlyBeans {
    public interface Box {}
    public interface Holder {
        Box getBox();
        int getCount();
    }
}
// ===== file: q/Use.kt =====
package q

import p.ReadOnlyBeans.Holder

fun undecidedCompoundDoesNotReportValReassignment(h: Holder) {
    h.box += 1 //~ K06004
    val done = 0
}

fun definiteWriteReportsValReassignment(h: Holder) {
    h.count = 2 //~ K21002 java-property-without-setter
}
