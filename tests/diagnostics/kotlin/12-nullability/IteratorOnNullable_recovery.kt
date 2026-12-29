//! verdict: kotlinc 2.4.20 reject h=78b9832c4e38f001 ITERATOR_ON_NULLABLE@4:15 INITIALIZER_TYPE_MISMATCH@20:20
//! tests: K12009 recovery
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

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
