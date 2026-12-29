//! verdict: kotlinc 2.4.20 reject h=0a9f147ffd347089 UNSAFE_CALL@3:33
//! tests: K12005 unsafe-index-on-nullable
fun first(xs: IntArray?): Int = xs[0]
                             // ^^ K12005
