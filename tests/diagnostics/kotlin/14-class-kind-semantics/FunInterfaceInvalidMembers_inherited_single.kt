//! tests: K14007 inherited-single
//! expect: none
fun interface Base {
    fun run(): Int
}

fun interface Sub : Base
fun interface Fn : () -> Int
