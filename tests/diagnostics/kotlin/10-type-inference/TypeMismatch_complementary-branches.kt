//! verdict: kotlinc 2.4.20 reject h=9fe1627302bf2ae2 INITIALIZER_TYPE_MISMATCH@23:24 INITIALIZER_TYPE_MISMATCH@24:19 INITIALIZER_TYPE_MISMATCH@31:29 INITIALIZER_TYPE_MISMATCH@32:24 INITIALIZER_TYPE_MISMATCH@43:24 INITIALIZER_TYPE_MISMATCH@44:19 INITIALIZER_TYPE_MISMATCH@55:22 INITIALIZER_TYPE_MISMATCH@68:24 INITIALIZER_TYPE_MISMATCH@69:19
// Each branch leaves open a type argument that another one knows. The
// element type each declaration asks for is the one the branches decide.
open class Both<A, B>(val first: A, val second: B)

class Sub<A, B>(first: A, second: B) : Both<A, B>(first, second)

fun expected(flag: Boolean) {
    val left: Pair<List<Int>, List<String>> =
        if (flag) Pair(emptyList(), listOf("x")) else Pair(listOf(1), emptyList())
    val right: Pair<List<Int>, List<String>> =
        if (flag) Pair(listOf(1), emptyList()) else Pair(emptyList(), listOf("x"))
    println("$left $right")
}

fun inferred(count: Int) {
    val left =
        when (count) {
            0 -> Pair(emptyList(), listOf("x"))
            1 -> Pair(listOf(1), emptyList())
            else -> Pair(listOf(2), listOf("y"))
        }
    val number: String = left.first.first() //~ K08001 complementary-branches
    val text: Int = left.second.first() //~ K08001 complementary-branches
    val right =
        when (count) {
            0 -> Pair(listOf(1), emptyList())
            1 -> Pair(emptyList(), listOf("x"))
            else -> Pair(listOf(2), listOf("y"))
        }
    val laterNumber: String = right.first.first() //~ K08001 complementary-branches
    val laterText: Int = right.second.first() //~ K08001 complementary-branches
    println("$number $text $laterNumber $laterText")
}

fun subclass(count: Int) {
    val joined =
        when (count) {
            0 -> Both(emptyList(), listOf("x"))
            1 -> Sub(listOf(1), emptyList())
            else -> Both(listOf(2), listOf("y"))
        }
    val number: String = joined.first.first() //~ K08001 complementary-branches
    val text: Int = joined.second.first() //~ K08001 complementary-branches
    println("$number $text")
}

fun nullable(count: Int) {
    val joined =
        when (count) {
            0 -> Pair(emptyList(), listOf<String?>("x"))
            1 -> Pair(listOf(1), emptyList())
            else -> Pair(listOf(2), listOf("y"))
        }
    val text: String = joined.second.first() //~ K12001 complementary-branches
    println(text)
}

fun caught() {
    val joined =
        try {
            Pair(emptyList(), listOf("x"))
        } catch (e: IllegalStateException) {
            Pair(listOf(1), emptyList())
        } catch (e: IllegalArgumentException) {
            Pair(listOf(2), listOf("y"))
        }
    val number: String = joined.first.first() //~ K08001 complementary-branches
    val text: Int = joined.second.first() //~ K08001 complementary-branches
    println("$number $text")
}
