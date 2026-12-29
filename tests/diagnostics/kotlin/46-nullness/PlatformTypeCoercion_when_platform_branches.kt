//! tests: K46001 when-platform-branches
// The `when` a declared subject is written in has the reports about its value.
fun returned(key: String): String {
    return when (val name = key) { //~ K46001 returned
        "a" -> System.getProperty(name)
        else -> System.getProperty("b")
    }
}

fun expressionBody(key: String): String = when (val name = key) { //~ K46001 expression-body
    "a" -> System.getProperty(name)
    else -> System.getProperty("b")
}

fun assigned(key: String): String {
    val first: String = when (val name = key) { //~ K46001 initializer
        "a" -> System.getProperty(name)
        else -> System.getProperty("b")
    }
    var last: String = first
    last = when (val name = key) { //~ K46001 reassigned
        "a" -> System.getProperty(name)
        else -> System.getProperty("b")
    }
    return last
}
