open class A
open class B

fun <T> f() where T : A, T : B = Unit
  // ^ K09008
