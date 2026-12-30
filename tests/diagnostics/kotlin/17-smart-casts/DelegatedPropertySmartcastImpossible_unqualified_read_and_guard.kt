class Delegate {
    operator fun getValue(thisRef: Any?, property: Any?): String? = null
    operator fun setValue(thisRef: Any?, property: Any?, value: String?) {}
}

class C {
    val x: String? by Delegate()
    fun f(other: Boolean): Int {
        if (x != null && other) {
            return x.length
                // ^ K17003 unqualified-read
        }
        return 0
    }
}
