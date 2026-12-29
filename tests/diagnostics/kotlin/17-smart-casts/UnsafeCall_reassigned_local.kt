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
        p.length
    }

    fun implicit() {
        if (this.p == null) return
        this.p.length //~ K17001 before-implicit-write
        p = null
        this.p.length
    }

    fun loop(c: Boolean) {
        if (p == null) return
        p.length //~ K17001 before-loop-write
        while (c) {
            this.p = null
            p.length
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
