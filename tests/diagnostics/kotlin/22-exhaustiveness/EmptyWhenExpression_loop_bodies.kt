//! tests: K22004 loop-bodies
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=63b2082b5277e1c5
fun f(flag: Boolean, n: Int, xs: List<Int>) {
    while (flag) when (n) {}
    do when (n) {} while (flag)
    for (x in xs) when (n) {}
}
