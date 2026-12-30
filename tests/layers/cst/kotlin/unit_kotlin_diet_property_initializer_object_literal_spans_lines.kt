//! cst: both
val a: Any =
    object : Runnable {
        override fun run() { val x = 1 }
    }
fun next() {}
