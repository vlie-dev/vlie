//! verdict: kotlinc 2.4.20 reject h=fad2f40ff6b010ee UNRESOLVED_REFERENCE@4:39
//! tests: K06003 binary-entry
//! tests: K06003 recovery-after-entry
fun broken(value: java.time.DayOfWeek.MONDAY) {} //~ K06003

fun valid(): java.time.DayOfWeek? = java.time.DayOfWeek.MONDAY
