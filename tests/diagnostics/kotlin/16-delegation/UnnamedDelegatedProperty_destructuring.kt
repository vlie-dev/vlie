//! tests: K16013 destructuring
fun use(pair: Pair<Int, Int>) {
    val (a, b) by lazy { pair } //~ K02025
}
