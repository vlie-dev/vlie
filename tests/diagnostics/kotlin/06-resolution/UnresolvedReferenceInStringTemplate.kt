// A `$name` in a string template reads the variable it names, so a name
// nothing declares is unresolved there as anywhere else.
fun greet(name: String): String {
    val greeting = "Hello, $name and ${name.length}"
    return "$greeting, $missing"
//                      ^^^^^^^ K06004
}
