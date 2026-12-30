//! verdict: kotlinc 2.5.0 reject h=6c553ec36041955f UNSAFE_CALL@7:6 UNSAFE_CALL@14:6 SMARTCAST_IMPOSSIBLE@22:9 UNSAFE_CALL@24:10 SMARTCAST_IMPOSSIBLE@29:9 UNSAFE_CALL@31:15 SMARTCAST_IMPOSSIBLE@36:9 UNSAFE_CALL@39:14 UNSAFE_CALL@49:6 UNSAFE_CALL@55:10 UNSAFE_CALL@62:6 UNSAFE_CALL@70:12
fun reassigned(start: String?) {
    var x = start
    if (x == null) return
    x.length
    x = null
    x.length //~ K12004 reassigned-local
}

fun maybeAssigned(start: String?, c: Boolean) {
    var x = start
    if (x == null) return
    if (c) { x = null }
    x.length //~ K12004 conditional-write
}

class Properties {
    var p: String? = null

    fun explicit() {
        if (p == null) return
        p.length //~ K17001 before-explicit-write
        this.p = null
        p.length //~ K12004 reassigned-property
    }

    fun implicit() {
        if (this.p == null) return
        this.p.length //~ K17001 before-implicit-write
        p = null
        this.p.length //~ K12004 reassigned-property
    }

    fun loop(c: Boolean) {
        if (p == null) return
        p.length //~ K17001 before-loop-write
        while (c) {
            this.p = null
            p.length //~ K12004 reassigned-property
        }
    }
}

fun increment(start: Int?) {
    var x = start
    if (x == null) return
    x++
    x = null
    x.inc() //~ K12004 reassigned-number
}

fun writeInGuard(start: String?, c: Boolean) {
    var x = start
    if (x != null && if (c) { x = null; true } else false) {
        x.length //~ K12004 guard-write
    }
}

fun writeInExitGuard(start: String?, c: Boolean) {
    var x = start
    if (x == null || if (c) { x = null; false } else true) return
    x.length //~ K12004 exit-guard-write
}

fun savedValueAfterQualifiedWrite(other: Properties) {
    if (other.p == null) return
    val saved = other.p ?: return
    other.p = null
    saved.length
    other.p.length //~ K12004 reassigned-property
}
