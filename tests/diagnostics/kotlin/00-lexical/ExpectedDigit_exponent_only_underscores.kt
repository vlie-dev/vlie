//! verdict: kotlinc 2.5.0 reject h=749d41af20457120 ILLEGAL_UNDERSCORE@3:9
//! tests: K00013 exponent-only-underscores
val a = 1e__ //~ K00013
