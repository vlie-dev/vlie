//! expect: none
//! verdict: kotlinc 2.5.0 accept h=bd966595ca8a6988
//! tests: K06004 safe-cast-elvis-write
interface Origin
interface Detail { val number: Int }

fun elvis(value: Origin, other: Origin): Int {
    var current = value
    (current as? Detail)?.let { current = other; it.number } ?: return 0
    return current.number
}
