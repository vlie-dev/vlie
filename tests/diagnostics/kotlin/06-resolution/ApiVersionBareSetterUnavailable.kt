//! tests: K06004 api-version-unavailable
//! varies: unqualified property read and assignment write
//! api-version: 2.0
//! verdict: kotlinc 2.4.21 reject h=dc1f80db3a38180c UNRESOLVED_REFERENCE@10:5
@set:SinceKotlin("2.1")
var item: Int = 0

fun use() {
    val ok = item
    item = ok + 1 //~ K06004
}
