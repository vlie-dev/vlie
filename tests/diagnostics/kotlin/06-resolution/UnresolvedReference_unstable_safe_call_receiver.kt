//! verdict: kotlinc 2.5.0 reject h=fe4956c814838bae UNRESOLVED_REFERENCE@4:36 UNRESOLVED_REFERENCE@11:36 UNRESOLVED_REFERENCE@21:32
class A(var p: Any?) {
    fun f(): Int? {
        if (p is String) return p?.length //~ K06004
        return null
    }
}

class B(var p: CharSequence?) {
    fun f(): String? {
        if (p is String) return p?.lowercase() //~ K06004
        return null
    }
}

fun later(b: () -> Unit) {}

fun captured(s: Any?): Int? {
    var x = s
    later { x = 1 }
    if (x is String) return x?.length //~ K06004
    return null
}

class Stable(val p: Any?) {
    fun f(): Int? {
        if (p is String) return p?.length
        return null
    }
}
