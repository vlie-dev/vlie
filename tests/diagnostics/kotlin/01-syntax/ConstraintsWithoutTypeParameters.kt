//! tests: K01047 code-after-the-fault
//! tests: K01047 own-type-parameters
//! verdict: kotlinc 2.4.20 reject h=28884fe9ce0da70a SYNTAX@6:28 SYNTAX@7:23 SYNTAX@9:20 SYNTAX@10:30
// Constraints are on the declaration's own type parameters.
class Outer<T> {
    fun function(value: T) where T : Any {} //~ K01047 function
    val property: Int where T : Any get() = 1 //~ K01047 property
}
class NoParameters where Int : Any //~ K01047 class
val anonymous = fun (x: Int) where Int : Any {} //~ K01047 anonymous-function
fun <T> valid(value: T) where T : Any {}
val <T> T.validProperty: Int where T : Any get() = 1
