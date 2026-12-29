//! tests: K21002 compound-without-assign-operator
// `plusAssign` takes no `Int`, so `n += 1` is `n = n.plus(1)`, which
// reassigns the `val`.
class Num {
    operator fun plusAssign(s: String) {}
    operator fun plus(n: Int): Num = this
}

fun mismatch() {
    val n = Num()
    n += 1
 // ^ K21002
}
