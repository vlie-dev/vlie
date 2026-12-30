//! verdict: kotlinc 2.5.0 reject h=0ada2a952262cef7 NOT_A_LOOP_LABEL@3:20
fun f() {
    while (true) { break@missing } //~ K19004 break
}
