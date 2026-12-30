//! verdict: kotlinc 2.4.20 accept h=96abc8e618d552d3
//! tests: K06004 callable-reference-intersection-receiver
//! expect: none
interface First { fun first(): String }
interface Second

fun reference(value: Any) {
    if (value is First && value is Second) {
        val member = value::first
    }
}
