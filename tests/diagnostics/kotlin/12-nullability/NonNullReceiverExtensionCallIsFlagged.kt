fun String.measure(): Int = length
class Bag
fun Bag?.measure(): Int = 0

fun nonNullExtension(text: String?) = text.measure()
                                   // ^ K12004
