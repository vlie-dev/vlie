//! tests: K22006 loop-bodies
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=7eddaadb7fe7d623
fun f(flag: Boolean, n: Int, xs: List<Int>) {
    while (flag) when (n) { 1 -> Unit }
    do when (n) { 1 -> Unit } while (flag)
    for (x in xs) when (n) { 1 -> Unit }
}
