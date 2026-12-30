//! tests: K08001 replaced-equals
//! verdict: kotlinc 2.5.0 reject h=e146ad2cdb8ed0f3 INITIALIZER_TYPE_MISMATCH@15:39 INITIALIZER_TYPE_MISMATCH@18:47 INITIALIZER_TYPE_MISMATCH@21:41 INITIALIZER_TYPE_MISMATCH@24:39 INITIALIZER_TYPE_MISMATCH@27:35 INITIALIZER_TYPE_MISMATCH@30:38 INITIALIZER_TYPE_MISMATCH@33:40 INITIALIZER_TYPE_MISMATCH@36:39 INITIALIZER_TYPE_MISMATCH@40:54
// A class can replace `equals`, and so equal a value of another class.
open class Open
class Replaced {
    override fun equals(other: Any?) = true
}
open class Parent {
    override fun equals(other: Any?) = true
}
class Child : Parent()
data class Data(val n: Int)

fun open(open: Open, x: Any) {
    if (open == x) { val same: Open = x } //~ K08001 replaced-equals
}
fun replaced(replaced: Replaced, x: Any) {
    if (replaced == x) { val same: Replaced = x } //~ K08001 replaced-equals
}
fun inherited(child: Child, x: Any) {
    if (child == x) { val same: Child = x } //~ K08001 replaced-equals
}
fun data(data: Data, x: Any) {
    if (data == x) { val same: Data = x } //~ K08001 replaced-equals
}
fun number(n: Int, x: Any) {
    if (n == x) { val same: Int = x } //~ K08001 replaced-equals
}
fun decimal(n: Double, x: Any) {
    if (n == x) { val same: Double = x } //~ K08001 replaced-equals
}
fun rightOnly(x: Any) {
    if (x == "a") { val same: String = x } //~ K08001 replaced-equals
}
fun bothNullable(s: String?, x: Any?) {
    if (s == x) { val same: String? = x } //~ K08001 replaced-equals
}
fun assigned(first: Any, s: String) {
    var x = first
    if (x === run { x = 1; s }) { val same: String = x } //~ K08001 replaced-equals
}
