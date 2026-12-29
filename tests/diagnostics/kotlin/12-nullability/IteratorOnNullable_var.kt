//! verdict: kotlinc 2.4.20 reject h=2725aa5b430e9d15 ITERATOR_ON_NULLABLE@5:15
//! tests: K12009 var
fun f(xs: IntBox?) {
    var ys: IntBox? = xs
    for (y in ys) {
           // ^^ K12009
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
