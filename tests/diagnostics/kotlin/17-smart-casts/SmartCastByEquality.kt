//! expect: none
//! verdict: kotlinc 2.5.0 accept h=aa9532e11132333d EXTENSION_SHADOWED_BY_MEMBER@12:15
// Where `==` calls the `equals` of `Any`, of an enum or of `String`, or where
// the operands are one object, each operand has the type of the other.
enum class Mode { READ, WRITE { override fun toString() = "w" } }
class Plain
object Single

class Overloads {
    fun equals(other: Plain) = true
    fun equals(other: Any?, strict: Boolean) = strict
    fun Plain.equals(other: Any?) = true
}

fun string(s: String, x: Any?) {
    if (s == x) { val same: String = x }
}
fun literal(x: Any) {
    if ("a" == x) { val same: String = x }
}
fun enumerated(mode: Mode, x: Any) {
    if (mode == x) { val same: Mode = x }
}
fun constant(x: Any) {
    if (Mode.READ == x) { val same: Mode = x }
}
fun plain(plain: Plain, x: Any) {
    if (plain == x) { val same: Plain = x }
}
fun single(x: Any) {
    if (Single == x) { val same: Single = x }
}
fun <T : Mode> bounded(mode: T, x: Any) {
    if (mode == x) { val same: Mode = x }
}
fun nullable(mode: Mode?, x: Any) {
    if (mode == x) { val same: Mode = x }
}
fun identity(x: Any?, s: CharSequence) {
    if (x === s) { val same: CharSequence = x }
}
fun negated(plain: Plain, x: Any) {
    if (plain != x) return
    val same: Plain = x
}
fun alias(plain: Plain, x: Any) {
    val y = x
    if (plain == y) { val same: Plain = x }
}
fun subject(mode: Mode, x: Any) {
    when (mode) {
        x -> { val same: Mode = x }
        else -> {}
    }
}
fun overloads(overloads: Overloads, x: Any) {
    if (overloads == x) { val same: Overloads = x }
}
