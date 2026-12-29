//! verdict: kotlinc 2.4.20 accept h=ccfd3e3edcbafe3b
//! tests: K12009 iterator-on-non-null-iterable
//! expect: none
fun f(xs: IntBox) {
    for (x in xs) {
    }
}

class IntBox(private val value: Int) {
    private var done = false
    operator fun iterator(): IntBox = this
    operator fun hasNext(): Boolean = !done
    operator fun next(): Int {
        done = true
        return value
    }
}
