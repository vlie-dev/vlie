//! tests: K11003 bound-object-reference-predicate
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=8eb31bbc8697aa03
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

fun Rules?.label(): String = if (this == null) "none" else "rule"

val nullableQualifier: (Rules?) -> String = Rules?::label
val nullableQualifierForNonNullInput: (Rules) -> String = Rules?::label
