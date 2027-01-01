annotation class Ann

data class Source(val first: Int, val second: String)

fun followForms(a: Int, b: Int, delegate: Int) {
    val (a, b)
    a
    val (c, d) by delegate
}

fun softKeywordBracketLambda(block: (Pair<Int, Int>) -> Int) {
    block { [index, value] -> index + value }
}

fun annotatedFullForm(source: Source) {
    @Ann (val a = first, var b: String = second) = source
}

fun bracketedFullForm(source: Source) {
    [val a, var b: String] = source
    @Ann [val c, var d] = source
}

fun multiLineFullForm(source: Source) {
    (
        val x,
        val y
    ) = source
}

fun expressions(source: Source) {
    val annotated = (@Ann source as Source)
    val collection = [source, annotated]
}
