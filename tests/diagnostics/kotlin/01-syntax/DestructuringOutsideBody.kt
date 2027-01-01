//! language-version: 2.5
//! tests: K01020 pattern-then-code-after
//! tests: K01024 pattern-then-code-after
//! verdict: kotlinc 2.5.0 reject h=43ecc023d05a641a SYNTAX@10:5 SYNTAX@12:1 SYNTAX@15:17 SYNTAX@16:5
// Only a local variable can be destructured, not a property.
data class Two(val first: Int, val second: Int)

val pair = Two(1, 2)

val (first, second) = pair //~ K01020 property-pattern

(val first, val second) = pair //~ K01020 full-form

class Holder {
    private val (first, second) = pair //~ K01024 property-pattern
    (val first, val second) = pair //~ K01024 full-form
}

fun after(): Int = pair.first
