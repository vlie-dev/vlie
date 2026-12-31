//! verdict: kotlinc 2.5.0 reject h=ccf01bf09c6430d9 MANY_IMPL_MEMBER_NOT_IMPLEMENTED@10:1 MANY_IMPL_MEMBER_NOT_IMPLEMENTED@12:1 UNRESOLVED_REFERENCE@13:14
interface U1 {
    fun f(s: String) {}
}

interface U2 {
    fun f(s: String) {}
}

class Conflict(a: U1, b: U2) : U1 by a, U2 by b //~ K13006

class OwnUnresolved(a: U1, b: U2) : U1 by a, U2 by b {
    fun f(s: Missing) {} //~ K06001
}
