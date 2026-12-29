//! verdict: kotlinc 2.4.20 reject h=ab1eeef47cebaeb9 ITERATOR_ON_NULLABLE@4:21
//! tests: K12009 with-label
fun f(xs: IntBox?) {
    loop@ for (x in xs) {
                 // ^^ K12009
        break@loop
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
