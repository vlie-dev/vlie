//! verdict: kotlinc 2.4.20 reject h=092de7e2663d3bc1 WRONG_MODIFIER_TARGET@3:10
//! tests: K12012 redundant-nullable-suspend-paren
fun f(a: suspend (Int)??) {}
//                     ^ K12012
