//! tests: K06004 api-version-unavailable
//! varies: API version meets setter bound
//! api-version: 2.1
//! expect: none
//! verdict: kotlinc 2.4.21 accept h=6d2b8a88ed7c2a85
@set:SinceKotlin("2.1")
var item: Int = 0

fun use() {
    val ok = item
    item = ok + 1
}
