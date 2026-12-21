fun box(): String {
    val a: Any = ""
    return when (val result = a(a as String)) {
        "Any.invoke(String)" -> "OK"
        else -> result
    }
}
