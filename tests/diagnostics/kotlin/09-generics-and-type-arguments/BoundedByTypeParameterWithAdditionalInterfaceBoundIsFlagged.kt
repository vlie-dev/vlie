interface I

fun <T, U : T> g() where U : I = Unit
     // ^ K09011
