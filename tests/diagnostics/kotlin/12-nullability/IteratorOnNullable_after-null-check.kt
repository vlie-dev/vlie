//! verdict: kotlinc 2.4.20 accept h=f6b02c7ea89b43fe
//! tests: K12009 after-null-check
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
