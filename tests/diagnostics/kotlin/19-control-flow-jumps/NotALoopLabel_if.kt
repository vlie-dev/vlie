//! verdict: kotlinc 2.4.20 reject h=61b2fe54d34f3a82 NOT_A_LOOP_LABEL@3:35
fun b() {
    tag@ if (true) { while (true) continue@tag } //~ K19005 if
}
