//! tests: K13011 unresolved-supertype
class Lost : Missing() { //~ K06001
    override fun f(x: Int = 1) {}
}
