//! options: -Xuse-fir-experimental-checkers
//! varies: user-defined range functions still trigger K32002 as in kotlinc
package custom

infix fun Int.downTo(other: Int): Int = other
infix fun Int.until(other: Int): Int = other

fun use(value: Any?) {}

fun customRanges() {
    use(1 downTo 5) //~ K32002 down-to-runs-upward
    use(5 until 1) //~ K32002 until-has-no-elements
}
