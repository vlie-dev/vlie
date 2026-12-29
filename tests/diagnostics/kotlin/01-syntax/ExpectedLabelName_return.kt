fun f() {
    return@
//~^ K01019 return
}

fun after() { val x: Int = "" }
//~^ K08001
