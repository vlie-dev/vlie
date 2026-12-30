@Target(AnnotationTarget.EXPRESSION)
@Retention(AnnotationRetention.SOURCE)
annotation class Mark(val n: Int)

fun run(items: List<Pair<Int, Int>>, limit: Int): String {
    var total = 0
    for ((a, b) in items) {
        total += a * b
    }
    while (total > limit) total--
    do {
        val next = total + 1
        total = next
    } while (next < limit)
    val (first, second) = items.first()
    val delegated by lazy { first + second }
    val result = try {
        val transform = { x: Int -> x + second }
        val annotated = @Mark(1) transform(delegated)
        when (annotated) {
            0 -> items[0].first
            else -> if (total > 0) annotated else total
        }
    } catch (ex: RuntimeException) {
        -1
    } finally {
        total++
    }
    return "result=$result total=$total"
}
