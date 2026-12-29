//! expect: none
//! tests: K01004 dotted-receiver
//! verdict: kotlinc 2.4.20 accept h=1b3edea0a830cd45
val Int.twice get() = this * 2
fun Int.double() = this * 2
fun (Int).triple() = this * 3
