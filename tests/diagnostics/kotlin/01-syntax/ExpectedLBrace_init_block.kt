class A {
    init val a = 1
//~^ K01006 init-block
}

fun after() { val x: Int = "" }
//~^ K08001
