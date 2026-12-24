//! expect: none
fun first(env: Map<String, Set<String>>, name: String) {
    env[name]?.forEach { println(it) }
    val set = env[name] ?: emptySet()
    set.forEach { println(it) }
}

fun element(list: List<String>): Int = list[0].length

fun counted(counts: MutableMap<String, Int>): Int = counts["a"] ?: 0
