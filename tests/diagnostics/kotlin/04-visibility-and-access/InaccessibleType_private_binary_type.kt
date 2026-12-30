//! verdict: kotlinc 2.5.0 reject h=17265956b3d325b6 INVISIBLE_REFERENCE@3:49
//! tests: K04004 private-binary-type
private fun accept(value: java.util.Collections.EmptyList<*>) {} //~ K04004
