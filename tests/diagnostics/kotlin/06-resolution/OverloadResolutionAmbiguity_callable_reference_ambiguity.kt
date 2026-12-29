//! verdict: kotlinc 2.4.20 reject h=2092435d9cc9b0c5 OVERLOAD_RESOLUTION_AMBIGUITY@7:33
//! tests: K06008 callable-reference-ambiguity
fun amb(x: CharSequence) {}
fun amb(x: Comparable<String>) {}

fun test() {
    val a: (String) -> Unit = ::amb
    //~^ K06008
}
