//! tests: K14035 fun-interface
//! expect: none
fun interface F {
    fun f()
}

fun make() {
    val x = F { }
}
