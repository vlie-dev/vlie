//! verdict: kotlinc 2.4.20 reject h=d319221262ffe47b UNSAFE_CALL@7:43
//! tests: K12004 non-null-receiver-extension-call
fun String.measure(): Int = length
class Bag
fun Bag?.measure(): Int = 0

fun nonNullExtension(text: String?) = text.measure()
                                   // ^ K12004
