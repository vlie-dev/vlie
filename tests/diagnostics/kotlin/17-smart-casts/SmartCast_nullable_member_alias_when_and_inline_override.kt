//! expect: none
//! verdict: kotlinc 2.5.0 accept h=9f48e691dda3284f
class Holder(var p: CharSequence?) {
    fun nullableMemberSafeCall(): Int? {
        if (p is String) return p?.length
        return null
    }
}

fun later(b: () -> Unit) {}

fun aliasCapture(p: Int?): Int {
    var x = p
    if (x == null) return 0
    later { x = 1 }
    return x.inc()
}

fun subjectlessWhen(c: Boolean, foo: () -> String?): Int {
    var x: String? = null
    return when {
        (if (c) { x = foo(); true } else false) && x != null -> x.length
        else -> 0
    }
}

open class ShadowBase {
    var x: Int = 0
}

fun localClassMemberWriteDoesNotCaptureOuterVar(s: String?): Int {
    var x = s
    if (x == null) return 0
    class Declared {
        var x: Int = 0
        fun write() { this.x = 1 }
    }
    class Inherited : ShadowBase() {
        fun write() { this.x = 1 }
    }
    val d = Declared()
    d.write()
    val i = Inherited()
    i.write()
    return x.length
}
