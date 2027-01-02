//! tests: K01065 loop-bodies
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=3930023e5080eff8
fun f(flag: Boolean, xs: List<Int>) {
    var x = 0
    while (flag) x = 1
    do x = 2 while (flag)
    for (i in xs) { x = i }
}
