//! verdict: kotlinc 2.4.20 reject h=1d7b03e8d905c6e0 NONE_APPLICABLE@19:7 NONE_APPLICABLE@20:7 NONE_APPLICABLE@21:5 ARGUMENT_TYPE_MISMATCH@22:7 NONE_APPLICABLE@23:7 UNRESOLVED_REFERENCE_WRONG_RECEIVER@24:7 UNRESOLVED_REFERENCE@25:10
// Operators exist and none takes the operands: kotlinc reports the operator
// when several functions, or one extension, don't fit. When it is one member,
// or one overload of the number of indices, it reports the argument, for
// which Vlie has no report.
class V {
    operator fun plus(o: V): V = this
    operator fun plus(o: Int): V = this
    operator fun compareTo(o: V): Int = 0
    operator fun compareTo(o: Int): Int = 0
    operator fun get(i: Int): V = this
    operator fun get(i: Int, j: Int): V = this
}
class E
operator fun Int.minus(o: E): Int = this
class Counter { operator fun get(i: Int): Int = i }

fun inapplicable(a: V, e: E, i: Int, c: Counter) {
    a + "" //~ K11003 plus
    a < "" //~ K11003 compare-to
    a[1, 2, 3] //~ K11003 number-of-indices
    a[""]
    i < "" //~ K11003 library-overloads
    e - e //~ K06011 receiver
    c[1] += 1 //~ K06004 value-written-back-without-set
}
