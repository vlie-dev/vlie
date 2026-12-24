//! verdict: kotlinc 2.4.20 reject h=32c11bed3f0d7200 UNRESOLVED_REFERENCE@11:7 UNRESOLVED_REFERENCE@12:7 UNRESOLVED_REFERENCE@13:7 UNRESOLVED_REFERENCE@14:7 UNRESOLVED_REFERENCE@15:7 UNRESOLVED_REFERENCE_WRONG_RECEIVER@16:6 UNRESOLVED_REFERENCE_WRONG_RECEIVER@17:6 UNRESOLVED_REFERENCE@18:7 NONE_APPLICABLE@19:7 NONE_APPLICABLE@20:7 UNRESOLVED_REFERENCE@20:7 UNRESOLVED_REFERENCE@21:5 UNRESOLVED_REFERENCE@22:5 UNRESOLVED_REFERENCE@23:5 UNRESOLVED_REFERENCE@24:6 UNRESOLVED_REFERENCE@25:5 UNRESOLVED_REFERENCE@26:7 NO_GET_METHOD@27:6 NO_GET_METHOD@28:6 NO_SET_METHOD@29:6 NO_SET_METHOD@30:6 NO_SET_METHOD@31:6 NONE_APPLICABLE@33:9
// kotlinc reports an operator that no function declares at its token, a
// prefix one at the whole expression, and a missing `get` or `set` at the
// brackets. The library's `rangeTo` and `contains` extensions take other
// receivers.
class V
class ReadOnly { operator fun get(i: Int): V = V() }

fun missing(a: V, b: V, r: ReadOnly) {
    var v = a
    a + b //~ K06004 plus
    a - b //~ K06004 minus
    a * b //~ K06004 times
    a / b //~ K06004 div
    a % b //~ K06004 rem
    a..b //~ K06011 range-to
    a..<b //~ K06011 range-until
    a < b //~ K06004 compare-to
    a in b //~ K11003 contains
    a !in b //~ K11003 not-contains
    -a //~ K06004 unary-minus
    +a //~ K06004 unary-plus
    !a //~ K06004 not
    v++ //~ K06004 postfix-inc
    --v //~ K06004 prefix-dec
    v += b //~ K06004 plus-assign-and-plus
    a[1] //~ K06004 get
    a[1, 2] //~ K06004 get-of-two-indices
    a[1] = b //~ K06004 set
    r[1] = b //~ K06004 set-beside-get
    r[1, 2] = b //~ K06004 set-of-two-indices
    when (a) {
        in b -> {} //~ K11003 when-condition
        else -> {}
    }
}
