//! tests: K06008 constructor-beside-defaulted-factory
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=b7d2ec24e66bcc17
// A factory function that leaves a parameter to its default competes with the
// constructors of its class by the types of the arguments it is given.
class Named(val n: Int, val tag: String = "")

fun Named(first: String, second: String = "b"): String = first + second

fun Named(vararg numbers: Int, label: String): String = label

val constructed: Named = Named(1)
val named: Named = Named(tag = "t", n = 2)
val defaulted: String = Named("a")
val reordered: String = Named(second = "s", first = "f")
val spread: String = Named(1, 2, label = "x")
val empty: String = Named(label = "x")
