//! verdict: kotlinc 2.4.20 reject h=b9d7abbfe5c7cf96 CONFLICTING_IMPORT@28:10 CONFLICTING_IMPORT@29:16 CONFLICTING_IMPORT@30:10 CONFLICTING_IMPORT@32:10 CONFLICTING_IMPORT@33:16 CONFLICTING_IMPORT@34:10 OVERLOAD_RESOLUTION_AMBIGUITY@36:17 OVERLOAD_RESOLUTION_AMBIGUITY@37:18 OVERLOAD_RESOLUTION_AMBIGUITY@37:32 OVERLOAD_RESOLUTION_AMBIGUITY@38:19
// Imports of two typealiases, of a class and a typealias, and of two nested
// classes conflict as those of two classes do. The conflict is reported at the
// import and not again at a use. A function has a name of its own beside a class.
// ===== file: a.kt =====
package a

class Named
object Mixed
class Outer {
    class Nested
}
typealias Text = String
class Maker
// ===== file: b.kt =====
package b

typealias Mixed = String
class Outer {
    class Nested
}
typealias Text = CharSequence
fun Maker(count: Int) = count
// ===== file: main.kt =====
package app

import a.Maker
import a.Mixed
import a.Outer.Nested
import a.Text
import b.Maker
import b.Mixed //~ K03005 alias-and-nested-class
import b.Outer.Nested //~ K03005 alias-and-nested-class
import b.Text //~ K03005 alias-and-nested-class

fun text(value: Text) {}
fun mixed(value: Mixed): Any = Mixed
fun nested(value: Nested) {}
fun maker(value: Maker): Int = Maker(1)
