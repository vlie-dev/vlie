//! tests: K32001 unsuppressed-sibling
fun use(value: Any?) {}

fun hidden(x: Int) {
    @Suppress("DIVISION_BY_ZERO")
    val a = x / 0
    use(a)
    use(x / 0) //~ K32001 unsuppressed-sibling
}
