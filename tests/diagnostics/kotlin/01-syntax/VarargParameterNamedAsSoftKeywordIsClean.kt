//! verdict: kotlinc 2.4.20 accept h=f8244cd44fdc9146
//! expect: none
open class BaseRule(val cfg: Any, val desc: String)
fun mkCfg(vararg p: Pair<String, Any>): Any = p
private open class TestRule(vararg data: Pair<String, Any>) : BaseRule(mkCfg(*data), "description")
class Values(private vararg val data: Int) {
    val count: Int = data.size
}
class Names(vararg value: String) {
    val count: Int = value.size
}
