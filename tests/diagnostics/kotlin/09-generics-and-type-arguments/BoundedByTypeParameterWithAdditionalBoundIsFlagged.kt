open class A

fun <T, U : T> f() where U : A = Unit
     // ^ K09011
