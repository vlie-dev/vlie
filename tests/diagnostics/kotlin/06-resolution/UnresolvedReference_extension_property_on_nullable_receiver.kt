//! tests: K06004 extension-property-on-nullable-receiver
//! verdict: kotlinc 2.4.20 reject h=465fa2c9ab5171a4 UNSAFE_CALL@10:37 UNRESOLVED_REFERENCE@11:39
// ===== file: Holder.java =====
public class Holder {
    public Holder other() { return null; }
}
// ===== file: Use.kt =====
val Holder.label: String get() = ""

fun nullable(h: Holder?): String = h.label //~ K12004
fun wrong(h: Holder): Int = h.other().length //~ K06004
//~^ K46001
