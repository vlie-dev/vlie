//! verdict: kotlinc 2.4.20 reject h=9175ee7c35a4fd12 SYNTAX@3:9 INITIALIZER_TYPE_MISMATCH@7:26
class A {
    init val a = 1
//~^ K01006 init-block
}

fun after() { val x: Int = "" }
//~^ K08001
