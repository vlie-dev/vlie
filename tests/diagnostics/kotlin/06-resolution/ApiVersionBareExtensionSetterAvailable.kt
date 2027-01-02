//! tests: K06004 api-version-unavailable
//! varies: implicit extension receiver and API version meets setter bound
//! api-version: 2.1
//! expect: none
//! verdict: kotlinc 2.4.21 accept h=7ad3ac9545a2fb96
class Receiver

@set:SinceKotlin("2.1")
var Receiver.item: Int
    get() = 0
    set(value) {}

fun Receiver.use() {
    val ok = item
    item = ok + 1
}
