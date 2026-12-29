fun f(a: Int) {
    when (a) {
        else println()
//~^ K01012 else
    }
}

fun after() { val x: Int = "" }
//~^ K08001
