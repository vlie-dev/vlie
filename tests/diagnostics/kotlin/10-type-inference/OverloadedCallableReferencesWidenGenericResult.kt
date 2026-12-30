//! tests: K11003 shared-callable-input-with-revisable-result
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=892be4a8e0e273a6
fun <T> choose(first: T, second: T): T = first

interface Input {
    fun left(): Left
    fun right(): Right
    fun right(index: Int): Right
}
interface Left
interface Right

fun test() {
    choose(Input::left, Input::right)
}
