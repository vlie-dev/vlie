//! verdict: kotlinc 2.4.20 reject h=ed05964e09e3b5a5 SYNTAX@2:21 INITIALIZER_TYPE_MISMATCH@7:26
@file:[Suppress("x")
//~^ K01002 file-annotation-list

val a = 1

fun after() { val x: Int = "" }
//~^ K08001
