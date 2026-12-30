//! tests: K10003 pcla-nested-collection-callbacks
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=9396fa0b2df21e1f RETURN_VALUE_NOT_USED_COERCION@14:9 RETURN_VALUE_NOT_USED@20:9 RETURN_VALUE_NOT_USED_COERCION@28:28 RETURN_VALUE_NOT_USED@34:9
//! types: recorded
fun mapInLoop(): Map<Int, String> {
    val result = buildMap {
        for (entry in this) { put(1, "text") }
        put(2, "more")
    }
    return result
}
fun mapDestructuring(): Map<Int, String> {
    val result = buildMap {
        mapValues { (key: Int, value: String) -> value + key }
    }
    return result
}
fun flattened(values: List<String>): List<String> {
    val result = buildList {
        flatMap { values }
        add("text")
    }
    return result
}
fun related(values: List<String>): List<String?> {
    val result = buildList {
        add(null)
        addAll(buildList { flatMap { values } })
    }
    return result
}
fun identityList(values: List<String>): List<String> {
    val result = buildList {
        flatMap { listOf(it) }
        add("text")
    }
    return result
}
interface Action<in T> { fun stop() }
fun <T> action(block: (Action<T>) -> Unit): T = TODO()
fun <T> Action<T>.resumeWith(value: T) {}
fun handler(stop: () -> Unit, proceed: () -> Unit) {}
fun callableInCallback(): Int = action { a -> handler(a::stop) { a.resumeWith("text") } }.length
