//! expect: none
object Box

operator fun Box.getValue(thisRef: Int, property: Int): Int = 1

fun f() {
    val x by Box
}
