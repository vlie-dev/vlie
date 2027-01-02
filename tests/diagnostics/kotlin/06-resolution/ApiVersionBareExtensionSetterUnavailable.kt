//! tests: K06004 api-version-unavailable
//! varies: implicit extension receiver and unavailable setter
//! api-version: 2.0
//! verdict: kotlinc 2.4.21 reject h=b3bcfdd11aee3b75 UNRESOLVED_REFERENCE@14:5
class Receiver

@set:SinceKotlin("2.1")
var Receiver.item: Int
    get() = 0
    set(value) {}

fun Receiver.use() {
    val ok = item
    item = ok + 1 //~ K06004
}
