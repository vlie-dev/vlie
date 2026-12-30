//! verdict: kotlinc 2.4.20 reject h=58ce31abf4fe27fd UNSAFE_CALLABLE_REFERENCE@5:18
//! tests: K12011 on-nullable-var
fun f(s: String?) {
    var t: String? = s
    val ref = t::length
           // ^ K12011
}
