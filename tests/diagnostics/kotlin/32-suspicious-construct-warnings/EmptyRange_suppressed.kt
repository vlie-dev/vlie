//! tests: K32002 unsuppressed-sibling
//! options: -Xuse-fir-experimental-checkers
fun use(value: Any?) {}

fun hidden() {
    @Suppress("EMPTY_RANGE")
    val a = 10..1
    use(a)
    use(10..1) //~ K32002 unsuppressed-sibling
}
