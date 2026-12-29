//! verdict: kotlinc 2.4.20 reject h=0daf597001e39e5f MULTIPLE_LABELS_ARE_FORBIDDEN@3:5
fun f() {
    a@ b@ while (true) { break } //~ K19007 two-labels
}
