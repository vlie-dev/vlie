//! verdict: kotlinc 2.4.20 reject h=3d34b85dc2f3913c SYNTAX@2:8 SYNTAX@2:8 INITIALIZER_TYPE_MISMATCH@5:26
val a: = 1
//~^ K01010 property

fun after() { val x: Int = "" }
//~^ K08001
