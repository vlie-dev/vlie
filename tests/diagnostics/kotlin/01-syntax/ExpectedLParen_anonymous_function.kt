//! verdict: kotlinc 2.4.20 reject h=2bf0f9e014f2d863 SYNTAX@2:12 INITIALIZER_TYPE_MISMATCH@5:26
val f = fun { }
//~^ K01007 anonymous-function

fun after() { val x: Int = "" }
//~^ K08001
