//! verdict: kotlinc 2.4.20 reject h=eea02187045d1d3b NOT_A_LOOP_LABEL@4:20
fun h() {
    fun inner() { target@ while (true) {} }
    while (true) { break@target } //~ K19004 label-in-other-function
}
