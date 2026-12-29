//! expect: none
//! tests: K11003 stable-capture-in-object-member
// A member of an object expression reads a captured `val`, parameter or never
// reassigned `var` with the smart cast in force where the object is written,
// and narrows it by its own checks.
interface Callback {
    fun on()
}

fun register(callback: Callback) {}

fun want(text: String) {}

fun afterEarlyReturn(value: String?) {
    if (value == null) return
    register(object : Callback {
        override fun on() {
            want(value)
        }
    })
}

fun insideTypeCheck(value: Any) {
    if (value is String) {
        register(object : Callback {
            override fun on() {
                want(value)
            }
        })
    }
}

fun checkedInTheMember(value: String?) {
    register(object : Callback {
        override fun on() {
            if (value != null) want(value)
        }
    })
}

fun typeCheckedInTheMember(value: Any) {
    register(object : Callback {
        override fun on() {
            if (value is String) want(value)
        }
    })
}

fun elvisReturn(value: String?) {
    val present = value ?: return
    register(object : Callback {
        override fun on() {
            want(present)
        }
    })
}

fun neverReassignedVar(value: String?) {
    var current = value
    if (current != null) {
        register(object : Callback {
            override fun on() {
                want(current)
            }
        })
    }
}

class Holder {
    fun nestedMember(value: String?) {
        if (value == null) return
        register(object : Callback {
            override fun on() {
                want(value)
            }
        })
    }
}
