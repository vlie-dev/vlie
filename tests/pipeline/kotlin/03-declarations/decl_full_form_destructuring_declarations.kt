annotation class Ann

data class Source(val first: Int, val second: String)

fun fullForm(source: Source) {
    (val first, val second) = source
    (val number: Int = first, val text = second) = source
    (var mutableNumber = first, var mutableText: String = second) = source
    @Ann (val annotatedFirst = first, var annotatedSecond: String = second) = source
}
