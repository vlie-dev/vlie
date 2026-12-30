//! expect: none
//! tests: K12006 null-checked-invoke
fun f(g: (() -> Int)?): Int {
    if (g != null) {
        return g()
    }
    return 0
}
