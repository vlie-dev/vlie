//! verdict: kotlinc 2.4.20 reject h=7a2f2fa76a3213dd UNSAFE_CALL@7:15
class Box<T>(val value: T)
typealias TextBox = Box<String>

fun unsafe(input: TextBox?): String {
    val box: TextBox? = input
    return box.value //~ K12004
}
