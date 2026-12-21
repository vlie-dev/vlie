data class Source(val first: Int, val second: String, val third: Long)

fun destructuringFor(sources: List<Source>) {
    for ([first, _: String, third: Long] in sources) {
        println(first + third)
    }
    for ((val number: Int = first, val text = second) in sources) {
        println(number + text.length)
    }
}
