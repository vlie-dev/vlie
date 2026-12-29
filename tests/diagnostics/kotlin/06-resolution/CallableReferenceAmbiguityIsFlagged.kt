//! verdict: kotlinc 2.4.20 reject h=c5b0c99c5d439220 OVERLOAD_RESOLUTION_AMBIGUITY@6:33
fun amb(x: CharSequence) {}
fun amb(x: Comparable<String>) {}

fun test() {
    val a: (String) -> Unit = ::amb
    //~^ K06008
}
