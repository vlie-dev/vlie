//! expect: none
//! verdict: kotlinc 2.4.20 accept h=da1cf3c30281b4c3
object Rules {
    internal fun accepts(value: String): Boolean = value.isNotBlank()
}

fun first(): String? {
    val values = buildList {
        add("one")
        add("two")
    }
    return values.firstOrNull(Rules::accepts)
}

class Filter {
    companion object {
        fun accepts(value: String): Boolean = value.isNotBlank()
    }
}

fun firstWithCompanion(values: List<String>): String? = values.firstOrNull(Filter.Companion::accepts)
