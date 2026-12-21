open class A
open class B

fun <T, U : A> f() where T : A, T : B = Unit
  // ^ K09008
