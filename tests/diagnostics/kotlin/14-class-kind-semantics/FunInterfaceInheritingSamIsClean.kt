//! expect: none
fun interface Base {
    fun run(): Int
}

fun interface Sub : Base
fun interface Fn : () -> Int
