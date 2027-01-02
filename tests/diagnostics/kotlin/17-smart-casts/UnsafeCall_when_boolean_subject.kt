//! tests: K12004 when-branch
//! verdict: kotlinc 2.5.0 reject h=e0e579f8563f1afb UNSAFE_CALL@12:19
class S(val length: Int)
fun ok(x: S?) {
    when (x != null) {
        true -> x.length
        false -> 0
    }
}
fun bad(x: S?) {
    when (x != null) {
        false -> x.length //~ K12004 when-branch
        true -> 0
    }
}
