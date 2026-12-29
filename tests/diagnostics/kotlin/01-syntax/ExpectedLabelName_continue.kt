fun f() {
    while (true) { continue@ }
//~^ K01019 continue
}

fun after() { val x: Int = "" }
//~^ K08001
