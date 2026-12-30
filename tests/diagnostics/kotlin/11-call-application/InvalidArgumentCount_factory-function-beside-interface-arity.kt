//! verdict: kotlinc 2.4.20 reject h=e71bc7ac84d413d2 TOO_MANY_ARGUMENTS@9:31
//! tests: K11002 factory-function-beside-interface-arity
package p

interface Shape

fun Shape(side: Int): Shape = object : Shape {}

fun wrong(): Shape = Shape(1, 2)
//~^ K11002
