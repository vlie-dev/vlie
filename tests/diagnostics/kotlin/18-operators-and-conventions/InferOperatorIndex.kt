//! expect: none
class StringMap {
    private val data = mutableMapOf<String, String>()

    operator fun get(key: String): String? = data[key]
    operator fun set(key: String, value: String) { data[key] = value }
}

class IntList {
    private val items = mutableListOf<Int>()

    operator fun get(index: Int): Int = items[index]
}

fun useIndex(map: StringMap, list: IntList) {
    val s: String? = map["key"]
    val n: Int = list[0]
}
