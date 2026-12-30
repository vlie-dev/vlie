//! verdict: kotlinc 2.4.20 accept h=d3efa7de7b457f40
//! tests: K06008 overloaded-reference-after-safe-call
//! expect: none
fun splitNames(names: String): List<String> =
    names.split(",").map(String::trim).filter(String::isNotEmpty)
fun readSet(names: String?): Set<String> = names?.split(",")?.map(String::trim)?.toSet().orEmpty()
fun joinNames(names: String?, extra: String): String? =
    names?.split(",")?.map(String::trim)?.toSet()?.plus(extra)?.joinToString(",")
fun <T> convert(values: List<T>, fn: (T) -> String) = values.map(fn)
fun local(names: List<String>): List<String> = convert(names, String::trim)
