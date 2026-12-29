//! tests: K06004 library-type-alias-member-use
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=1b08dc2dd4a9756e
package p

fun add(l: ArrayList<String>): Boolean = l.add("x")
fun first(l: ArrayList<String>?): String? = l?.get(0)
fun message(e: IllegalStateException): String? = e.message
fun length(s: StringBuilder): Int = s.length
fun qualified(l: kotlin.collections.ArrayList<String>): Int = l.size
