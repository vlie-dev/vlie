class Delegate {
    operator fun getValue(thisRef: Any?, property: Any?): String? = null
    operator fun setValue(thisRef: Any?, property: Any?, value: String?) {}
}

class C {
    val x: String? by Delegate()
    fun f(): Int {
        if (this.x != null) {
            return this.x.length
                // ^^^^^^ K17003 this-qualified
        }
        return 0
    }
}
