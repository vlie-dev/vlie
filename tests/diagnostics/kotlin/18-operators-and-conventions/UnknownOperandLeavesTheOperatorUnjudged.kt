//! verdict: kotlinc 2.4.20 reject h=1ac4cc84e84d6c83 UNRESOLVED_REFERENCE@11:22 OPERATOR_MODIFIER_REQUIRED@15:7 UNRESOLVED_REFERENCE@16:7 UNRESOLVED_REFERENCE_WRONG_RECEIVER@17:6 UNRESOLVED_REFERENCE@18:7 CANNOT_INFER_PARAMETER_TYPE@20:5 UNRESOLVED_REFERENCE@25:9
// An operand of an unknown type may fit after all, so Vlie reports only the
// operand. kotlinc also reports each operator that no function could take.
class V {
    operator fun plus(o: V): V = this
    fun minus(o: V): V = this
    operator fun set(i: Int, v: V) {}
    operator fun get(i: Int): V = this
}

fun unknown(a: V, b: Missing) { //~ K06001 type
    var v = a
    a + b
    b + a
    a - b
    a * b
    a..b
    a < b
    b in a
    b[1]
    b[1] = a
    a[1] = b
    a[1] += b
    v += b
    a + absent //~ K06004 value
}
