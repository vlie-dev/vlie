//! verdict: kotlinc 2.4.20 reject h=077e5c1d437d2c0a NOT_A_LOOP_LABEL@3:42
fun c() {
    sel@ when (1) { else -> while (true) break@sel } //~ K19005 when
}
