//! verdict: kotlinc 2.4.20 reject h=5eec602f0f8a3386 SYNTAX@3:12 SYNTAX@3:14 SYNTAX@3:18 SYNTAX@3:23 INITIALIZER_TYPE_MISMATCH@11:26
fun f(a: Int) {
    when (a; ) { else -> 1 }
//~^ K01001 when-subject
//~^^ K01021
//~^^^ K01021
//~^^^^ K01021
//~^^^^^ K01073
}

fun after() { val x: Int = "" }
//~^ K08001
