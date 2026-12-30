//! verdict: kotlinc 2.4.20 accept h=4009bafc01a02872
//! tests: K08001 compatible-vararg-array
//! expect: none
fun joined(vararg parts: String): String = parts.joinToString("/")

fun total(vararg ns: Int): Int = ns.sum()

fun primitive(vararg ns: Long): LongArray = ns

fun boxed(vararg ns: Int?): Array<out Int?> = ns

fun <T> listed(vararg items: T): List<T> = items.toList()

fun forwarded(vararg parts: String): String = joined(*parts)

fun counted(vararg parts: String): Int {
    var length = 0
    for (part in parts) {
        length += part.length
    }
    return length + parts.size
}

class Elements(private vararg val elements: String) : Iterable<String> {
    override fun iterator() = elements.iterator()
    override fun toString() = elements.joinToString("/")
}

class Totals(vararg val ns: Int) {
    fun sum(): Int = ns.sum()
}

fun external(e: Elements, t: Totals): Int = e.toString().length + t.ns.size
