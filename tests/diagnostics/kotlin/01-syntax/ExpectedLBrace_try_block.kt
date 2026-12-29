fun f() {
    try 1 finally {}
//~^ K01006 try-block
}

fun after() { val x: Int = "" }
//~^ K08001
