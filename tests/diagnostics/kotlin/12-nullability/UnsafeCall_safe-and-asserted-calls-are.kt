//! verdict: kotlinc 2.5.0 accept h=860949a249870ac8
//! tests: K12004 safe-and-asserted-calls-are
//! expect: none
fun a(s: String?): Int? = s?.length
fun b(s: String?): Int = s!!.length
