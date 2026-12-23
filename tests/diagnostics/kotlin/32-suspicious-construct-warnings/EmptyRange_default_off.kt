//! tests: K32002 off-without-experimental-checkers
//! expect: none
fun use(value: Any?) {}

fun runsBackward() {
    use(2..1)
    use(1 downTo 2)
    use(1 until 1)
    use(2..<2)
}
