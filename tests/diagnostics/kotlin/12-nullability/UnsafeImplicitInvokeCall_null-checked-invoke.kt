//! verdict: kotlinc 2.4.20 accept h=88e42fb901c84935
//! tests: K12006 null-checked-invoke
//! expect: none
fun run(g: (() -> Int)?): Int {
    if (g != null) {
        return g()
    }
    return 0
}
