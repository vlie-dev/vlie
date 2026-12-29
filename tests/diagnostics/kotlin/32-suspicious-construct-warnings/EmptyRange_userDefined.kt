//! options: -Xuse-fir-experimental-checkers
//! tests: K32002 non-empty-or-non-literal-bounds
//! varies: user-defined range functions do not trigger K32002
//! expect: none
package custom

infix fun Int.downTo(other: Int): Int = other
infix fun Int.until(other: Int): Int = other

fun use(value: Any?) {}

fun customRanges() {
    use(1 downTo 5)
    use(5 until 1)
}
