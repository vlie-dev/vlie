//! expect: none
fun <T> pick(): T = TODO()

fun useItTyped(): Int {
    val x: Int = pick()
    return x
}
