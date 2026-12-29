//! verdict: kotlinc 2.4.20 reject h=8430e3e779e68b7b UNSAFE_CALL@3:32
//! tests: K12004 on-nullable-param
fun length(s: String?): Int = s.length
                           // ^ K12004
