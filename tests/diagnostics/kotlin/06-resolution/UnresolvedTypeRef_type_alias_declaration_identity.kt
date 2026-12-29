//! tests: K06001 type-alias-declaration-identity
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=33f054299c73ece9
package aliasidentity

typealias Side = Int
typealias Sides<T> = List<T>

fun sum(sides: Sides<Side>): Side = sides.first()
