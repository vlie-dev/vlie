//! tests: K14033 unresolved-supertype
//! tests: K14034 unresolved-supertype
data class D(val x: Int) : Missing() //~ K06001
