//! expect: none
//! tests: K01010 missing-type
//! tests: K01030 missing-argument
//! tests: K01033 missing-type
//! tests: K01044 missing-type
//! tests: K01047 missing-bound
//! tests: K01058 missing-parameter-type
//! tests: K01059 missing-side
//! verdict: kotlinc 2.4.20 accept h=67f1ee375257f160
// `out` and `suspend` name types where no modifier can stand.
class out

class Box<T>

val named: Box<out> = Box<out>()

val projected: Box<out out> = Box<out>()

val function: suspend (x: Int, String) -> Unit = { _, _ -> }

fun <T> nonNull(x: T & Any): T & Any = x

val trailing: Map<Int, Int,> = mapOf()

class Task : Runnable {
    override fun run() {
        try {} catch (e: Exception) {}
    }
}

fun <T> bounded(x: T) where T : Any {}
