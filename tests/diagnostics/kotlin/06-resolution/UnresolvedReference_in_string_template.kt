//! verdict: kotlinc 2.4.20 reject h=daac2bd470279413 UNRESOLVED_REFERENCE@7:25
//! tests: K06004 in-string-template
// A `$name` in a string template reads the variable it names, so a name
// nothing declares is unresolved there as anywhere else.
fun greet(name: String): String {
    val greeting = "Hello, $name and ${name.length}"
    return "$greeting, $missing"
//                      ^^^^^^^ K06004
}
