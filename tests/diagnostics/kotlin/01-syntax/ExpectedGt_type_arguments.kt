//! verdict: kotlinc 2.4.20 reject h=9ea6480100c4da06 SYNTAX@2:16 INITIALIZER_TYPE_MISMATCH@5:26
val a: List<Int = TODO()
//~^ K01008 type-arguments

fun after() { val x: Int = "" }
//~^ K08001
