//! verdict: kotlinc 2.4.20 accept h=b7e0e394d13a6643
//! tests: K02007 implicit-loop-var
//! expect: none
fun f(xs: List<Pair<Int, Int>>) {
    for (x in xs) {}
    for ((a, b) in xs) {}
}
