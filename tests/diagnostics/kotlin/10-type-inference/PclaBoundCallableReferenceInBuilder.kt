//! tests: K10003 pcla-bound-callable-reference
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=4939e2f31c2be807
fun fromReference(value: String?): List<String> {
    val result = buildList {
        value?.let(::add)
    }
    return result
}
