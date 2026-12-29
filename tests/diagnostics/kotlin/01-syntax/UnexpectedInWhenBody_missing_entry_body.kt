//! verdict: kotlinc 2.4.20 reject h=a8be1d56ed43a999 SYNTAX@4:13 SYNTAX@8:16
fun bodies(x: Int) {
    when (x) {
        1 -> ; //~ K01025 missing-entry-body
        else -> {}
    }
    when (x) {
        else ->
    } //~ K01025 missing-entry-body
}
