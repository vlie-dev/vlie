//! verdict: kotlinc 2.4.20 reject h=a2390faaae3b0b82 SYNTAX@4:14 INITIALIZER_TYPE_MISMATCH@9:26
fun f(a: Int) {
    when (a) {
        else println()
//~^ K01012 else
    }
}

fun after() { val x: Int = "" }
//~^ K08001
