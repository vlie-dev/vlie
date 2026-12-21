data class Source(val first: Int, val second: String)

fun consume(block: (Source) -> Unit) {}

fun nameBased(source: Source, sources: List<Source>) {
    val (number = first, text: String = second) = source
    for ((val loopNumber: Int = first, val loopText = second) in sources) {
        consume { (value = first, label: String = second) ->
            println(number + loopNumber + value + text.length + loopText.length + label.length)
        }
    }
}
