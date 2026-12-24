interface Callback {
    fun on()
}

fun register(callback: Callback) {}

fun want(text: String) {}

fun unchecked(value: String?) {
    register(object : Callback {
        override fun on() {
            want(value)
         // ^^^^^^^^^^^ K11003 capture-without-smart-cast
        }
    })
}

fun checkedAfterTheObject(value: String?) {
    register(object : Callback {
        override fun on() {
            want(value)
         // ^^^^^^^^^^^ K11003 check-after-the-object-expression
        }
    })
    if (value == null) return
}
