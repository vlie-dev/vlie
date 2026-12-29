//! verdict: kotlinc 2.4.20 reject h=db323db9c3dadfce NOT_A_LOOP_LABEL@3:20
fun g() {
    while (true) { continue@nope } //~ K19004 continue
}
