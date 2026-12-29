//! expect: none
//! verdict: kotlinc 2.4.20 accept h=2c3f9a5ba287524e
//! tests: K12004 enclosing-builtin-member-extension
class Hash {
    var hash = 0
    fun hash(arg: Any?) {
        hash = 31 * hash + arg.hashCode()
    }
}

class Formatter {
    fun format(input: Int?) = input.toString()
}

class Box

fun Box.isEmpty(): Boolean = true

fun List<String>.checkExtensions(box: Box, text: String): Boolean {
    return box.isEmpty() && text.isEmpty()
}
