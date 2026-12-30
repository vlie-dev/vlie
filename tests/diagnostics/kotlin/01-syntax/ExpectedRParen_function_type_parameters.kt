//! verdict: kotlinc 2.4.20 reject h=56db353e940aaf38 SYNTAX@2:12 SYNTAX@2:13 SYNTAX@2:15 INITIALIZER_TYPE_MISMATCH@8:26
val f: (Int -> Unit = {}
//~^ K01001 function-type-parameters
//~^^ K01020
//~^^^ K01020
//~^^^^ K01020

fun after() { val x: Int = "" }
//~^ K08001
