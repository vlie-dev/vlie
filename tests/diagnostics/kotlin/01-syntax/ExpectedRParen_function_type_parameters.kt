val f: (Int -> Unit = {}
//~^ K01001 function-type-parameters
//~^^ K01020
//~^^^ K01020
//~^^^^ K01020
//~^^^^^ K01020

fun after() { val x: Int = "" }
//~^ K08001
