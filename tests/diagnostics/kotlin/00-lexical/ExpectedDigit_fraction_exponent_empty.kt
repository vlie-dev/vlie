//! tests: K00013 fraction-exponent-empty
//! verdict: kotlinc 2.4.20 reject h=ec59f70709d8bbb9 FLOAT_LITERAL_OUT_OF_RANGE@3:18
val leadingDot = .5e
//               ^^^ K00013
