//! verdict: kotlinc 2.4.20 reject h=85578cc2349ed38a SYNTAX@3:18 SYNTAX@3:18 INITIALIZER_TYPE_MISMATCH@7:26
fun f(a: Int) {
    when (val b: = a) { else -> {} }
//~^ K01010 when-subject
}

fun after() { val x: Int = "" }
//~^ K08001
