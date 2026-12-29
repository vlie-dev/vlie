//! cst: full
fun run(items: List<Any>, value: Int) {
    @Marker object : Runnable { override fun run() {} }
    @Marker val local = items[0]
    val length = (local as String).length + 1 * 2
    val check = local as String == "x"
    val result = when (value) {
        0 -> listOf(1, 2).map { n -> n + length }[0]
        else -> (items[0] as Int) + value
    }
}
