//! verdict: kotlinc 2.5.0 accept h=a457c211991e0f2c
//! tests: K09008 class-bound-with-interface-bound
//! expect: none
interface I
open class A

fun <T> f() where T : A, T : I = Unit
