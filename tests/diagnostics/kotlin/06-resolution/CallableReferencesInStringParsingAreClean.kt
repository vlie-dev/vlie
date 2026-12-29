//! expect: none
//! verdict: kotlinc 2.4.20 accept h=065a7530d4636a38
fun parse(text: String): List<String> {
    return text.trim().let { value ->
        value.split(",".toRegex()).map(String::trim).filter(String::isNotBlank)
    }
}

fun lengths(values: List<String>): List<Int> = values.map(String::length)

fun <T> Collection<T>.summary(): CharSequence = "collection"
fun <T> List<T>.summary(): String = "list"

fun summaries(groups: List<List<Int>>): List<String> {
    val result = groups.map(List<Int>::summary)
    return result
}
