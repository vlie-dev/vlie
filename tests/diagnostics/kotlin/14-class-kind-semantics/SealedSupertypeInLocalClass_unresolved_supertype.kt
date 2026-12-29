//! tests: K14029 unresolved-supertype
fun f() {
    class C : Missing() //~ K06001
}
