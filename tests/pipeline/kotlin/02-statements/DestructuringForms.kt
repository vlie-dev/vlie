data class Source(val first: Int, val second: String, val third: Long)

fun destructuringForms(source: Source) {
    val [first, _: String, third: Long] = source
    val (number: Int = first, text = second) = source
    (var mutableNumber: Int = first, val immutableText = second) = source
    println(first + third + number + text.length + mutableNumber + immutableText.length)
}
