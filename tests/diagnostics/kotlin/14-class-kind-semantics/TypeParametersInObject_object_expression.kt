//! tests: K14014 object-expression
//! expect: none
interface Runnable {
    fun run()
}

fun make(): Runnable = object : Runnable {
    override fun run() {}
}
