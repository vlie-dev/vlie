//! tests: K29003 unknown-assignment-operator
//! options: -Wextra
//! verdict: kotlinc 2.4.20 reject h=b35a654ab6f9d297 UNRESOLVED_REFERENCE@5:16
class V { operator fun plusAssign(other: V) {} }
fun f(v: V, b: Missing) { //~ K06001
    val local = v
    local += b
}
