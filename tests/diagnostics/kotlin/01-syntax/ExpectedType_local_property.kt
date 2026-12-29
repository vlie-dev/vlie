fun f() {
    val a: = 1
//~^ K01010 local-property
}

fun after() { val x: Int = "" }
//~^ K08001
