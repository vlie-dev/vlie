//! verdict: kotlinc 2.4.20 accept h=3f9147f85e799f3a
//! tests: K08001 binary-index-result-compatible
//! expect: none
fun first(env: Map<String, Set<String>>, name: String) {
    env[name]?.forEach { println(it) }
    val set = env[name] ?: emptySet()
    set.forEach { println(it) }
}

fun element(list: List<String>): Int = list[0].length

fun counted(counts: MutableMap<String, Int>): Int = counts["a"] ?: 0
