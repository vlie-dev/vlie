//! expect: none
package p

fun row(vararg xs: Int, tag: String): Int = 1

fun several(): Int = row(1, 2, 3, tag = "a")

fun none(): Int = row(tag = "a")
