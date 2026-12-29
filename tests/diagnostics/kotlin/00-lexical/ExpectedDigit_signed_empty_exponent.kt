//! verdict: kotlinc 2.4.20 reject h=9e2d10d7cbd0c718 FLOAT_LITERAL_OUT_OF_RANGE@3:9 FLOAT_LITERAL_OUT_OF_RANGE@4:9
//! tests: K00013 signed-empty-exponent
val a = 1E+ //~ K00013
val b = 1e- //~ K00013
