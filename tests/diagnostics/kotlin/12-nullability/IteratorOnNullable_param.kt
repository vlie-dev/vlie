//! verdict: kotlinc 2.4.20 reject h=fb5d24b9b5035a09 ITERATOR_ON_NULLABLE@4:15
//! tests: K12009 param
fun f(xs: IntBox?) {
    for (x in xs) {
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
