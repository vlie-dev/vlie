//! verdict: kotlinc 2.4.20 accept h=bcb8e3a9f4c06f1b
//! tests: K11007 leading-vararg-then-named
//! expect: none
package p

fun row(vararg xs: Int, tag: String): Int = 1

fun several(): Int = row(1, 2, 3, tag = "a")

fun none(): Int = row(tag = "a")
