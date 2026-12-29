//! verdict: kotlinc 2.4.20 reject h=a86963fa2af7f798 SYNTAX@3:12 SYNTAX@3:12 INITIALIZER_TYPE_MISMATCH@7:26
fun f() {
    val a: = 1
//~^ K01010 local-property
}

fun after() { val x: Int = "" }
//~^ K08001
