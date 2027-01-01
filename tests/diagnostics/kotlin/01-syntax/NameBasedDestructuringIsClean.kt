//! expect: none
annotation class Entry

data class Source(val first: Int, val second: Int)

fun parseEntries(source: Source) {
    @Entry (val left = first, var right: Int = second) = source
    @Entry [val a, var b] = source
}
