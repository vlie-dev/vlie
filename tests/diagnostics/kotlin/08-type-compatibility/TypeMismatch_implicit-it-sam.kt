//! tests: K08001 implicit-it-sam
//! verdict: kotlinc 2.4.20 accept h=84573aa0296e705c
//! expect: none
// A lambda written without a parameter list converts to an interface whose
// one method takes a parameter, which it names `it`.
fun interface Check {
    fun test(value: String): Boolean
}

fun f() {
    val empty: Check = { it.isEmpty() }
    val always: Check = { true }
    val task: Runnable = { }
}
