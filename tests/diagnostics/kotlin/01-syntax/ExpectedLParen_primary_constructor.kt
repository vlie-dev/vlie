//! verdict: kotlinc 2.4.20 reject h=35733483c824185b SYNTAX@2:28 INITIALIZER_TYPE_MISMATCH@5:26
class A private constructor { }
//~^ K01007 primary-constructor

fun after() { val x: Int = "" }
//~^ K08001
