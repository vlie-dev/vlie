//! expect: none
//! tests: K12006 narrowed-receiver
fun f(g: (() -> Int)?): Int {
    if (g != null) {
        return g()
    }
    return 0
}
