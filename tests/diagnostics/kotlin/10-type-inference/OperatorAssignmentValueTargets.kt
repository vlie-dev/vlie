//! tests: K10003 operator-assignment-value-targets
//! tests: K10006 operator-assignment-value-targets
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=c380dce39b7e6b0b
class Box<T>
fun <T> makeBox(): Box<T> = Box<T>()
operator fun Int.plusAssign(value: Box<Int>) {}
class Store<T> {
    operator fun set(index: Int, value: T) {}
}
fun check() {
    1 += makeBox()
    val values = Store<(String) -> Unit>()
    values[0] = { text -> val length: Int = text.length }
    values[1] = { val length: Int = it.length }
}
