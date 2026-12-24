//! verdict: kotlinc 2.4.20 reject h=38b1d05ecfe31758 ASSIGN_OPERATOR_AMBIGUITY@20:14 ASSIGN_OPERATOR_AMBIGUITY@21:12 ASSIGN_OPERATOR_AMBIGUITY@22:10 ASSIGN_OPERATOR_AMBIGUITY@23:14
// `a += b` can call `plusAssign` or write `plus` back. Both apply only when
// the target can be written a value of the result's type.
class V {
    operator fun plus(o: V): V = this
    operator fun plusAssign(o: V) {}
    operator fun minus(o: V): String = ""
    operator fun minusAssign(o: V) {}
}
class Holder(val fixed: V, var open: V)
class ReadOnly { operator fun get(i: Int): V = V() }
class Store {
    operator fun get(i: Int): V = V()
    operator fun set(i: Int, v: V) {}
}

fun both(parameter: V, h: Holder, r: ReadOnly, s: Store, array: Array<V>) {
    var variable = parameter
    val fixed = parameter
    variable += parameter //~ K06008 variable
    h.open += parameter //~ K06008 property
    s[1] += parameter //~ K06008 stored-through-set
    array[1] += parameter //~ K06008 array-element
    fixed += parameter
    parameter += parameter
    h.fixed += parameter
    r[1] += parameter
    // `minus` gives no value the variable can hold.
    variable -= parameter
}
