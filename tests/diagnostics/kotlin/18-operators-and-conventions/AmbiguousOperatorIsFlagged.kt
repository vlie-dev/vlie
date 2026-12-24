//! verdict: kotlinc 2.4.20 reject h=272aa42e8966d979 OVERLOAD_RESOLUTION_AMBIGUITY@40:7 OVERLOAD_RESOLUTION_AMBIGUITY@41:6 OVERLOAD_RESOLUTION_AMBIGUITY@42:7 OVERLOAD_RESOLUTION_AMBIGUITY@43:7 OVERLOAD_RESOLUTION_AMBIGUITY@44:5 OVERLOAD_RESOLUTION_AMBIGUITY@45:5 OVERLOAD_RESOLUTION_AMBIGUITY@46:5 OVERLOAD_RESOLUTION_AMBIGUITY@47:7 OVERLOAD_RESOLUTION_AMBIGUITY@48:7 OVERLOAD_RESOLUTION_AMBIGUITY@49:5
// Two functions take the operand and neither is more specific. A member tier
// that is ambiguous ends the search: the extension that fits exactly is not
// looked at.
interface I
interface J
class IJ : I, J

class V {
    operator fun plus(o: I): V = this
    operator fun plus(o: J): V = this
    operator fun rangeTo(o: I): V = this
    operator fun rangeTo(o: J): V = this
    operator fun contains(o: I): Boolean = true
    operator fun contains(o: J): Boolean = true
    operator fun compareTo(o: I): Int = 0
    operator fun compareTo(o: J): Int = 0
    operator fun get(o: I): V = this
    operator fun get(o: J): V = this
    operator fun get(o: I, i: Int): V = this
    operator fun get(o: J, i: Int): V = this
    operator fun set(o: I, v: V) {}
    operator fun set(o: J, v: V) {}
    operator fun minusAssign(o: I) {}
    operator fun minusAssign(o: J) {}
}
operator fun V.plus(o: IJ): V = this

class E
operator fun E.times(o: I): E = this
operator fun E.times(o: J): E = this

interface K1
interface K2
class K : K1, K2
operator fun K1.unaryMinus(): Int = 1
operator fun K2.unaryMinus(): Int = 2

fun ambiguous(a: V, b: IJ, e: E, k: K) {
    a + b //~ K06008 members-hide-the-exact-extension
    a..b //~ K06008 range
    b in a //~ K06008 contains
    a < b //~ K06008 comparison
    a[b] //~ K06008 get
    a[b, 1] //~ K06008 get-of-two-indices
    a[b] = a //~ K06008 set
    a -= b //~ K06008 minus-assign
    e * b //~ K06008 extensions
    -k //~ K06008 extension-receivers
}
