//! verdict: kotlinc 2.4.20 accept h=2327ead33a618b4f
//! tests: K12005 operator-after-null-check
//! expect: none
fun add(a: Int?, b: Int): Int {
    if (a != null) {
        return a + b
    }
    return b
}
