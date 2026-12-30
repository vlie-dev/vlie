//! tests: K08001 alias-subtyping
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=66259469b44c6016
typealias NullableName = String?
typealias Name = String
typealias Names = Array<Name>

fun widen(name: Name): Any = name
fun nullable(name: Name): NullableName = name
fun array(names: Names): Array<String> = names
typealias Text = CharSequence
fun <T : Text> bound(value: T): Text = value
