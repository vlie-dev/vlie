//! expect: none
//! tests: K01004 dotted-receiver
val Int.twice get() = this * 2
fun Int.double() = this * 2
fun (Int).triple() = this * 3
