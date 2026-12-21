//! expect: none
fun a(s: String?): Int? = s?.length
fun b(s: String?): Int = s!!.length
