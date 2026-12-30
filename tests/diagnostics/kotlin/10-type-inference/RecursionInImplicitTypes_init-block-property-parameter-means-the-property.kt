//! verdict: kotlinc 2.4.20 accept h=ccfff75ef9affb46
//! tests: K10001 init-block-property-parameter-means-the-property
//! expect: none
// In an `init` block the name of a `val`/`var` primary-constructor parameter
// means its property, which a `var` one lets the block assign; a plain one
// is the parameter.
class Path(x: Int, var parts: List<String>) {
    init {
        parts = parts.map { it.trim() }.filter { it.isNotBlank() }
        val count: Int = x
    }
}
class Outer { class Nested(var parts: List<String>) { init { parts = parts.filter { it.isNotBlank() } } } }
