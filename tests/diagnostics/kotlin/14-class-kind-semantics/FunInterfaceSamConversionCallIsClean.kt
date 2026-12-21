//! expect: none
fun interface Runnable {
    fun run()
}

fun make() {
    val x: Runnable = Runnable { }
}
