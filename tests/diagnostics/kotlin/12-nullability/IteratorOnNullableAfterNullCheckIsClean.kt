//! expect: none
fun f(xs: IntBox?) {
    if (xs != null) {
        for (x in xs) {
        }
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
