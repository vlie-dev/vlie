//! verdict: kotlinc 2.5.0 reject h=4f0ebd861330b704 SMARTCAST_IMPOSSIBLE@8:9 SMARTCAST_IMPOSSIBLE@9:9 UNSAFE_CALL@14:19 UNSAFE_CALL@15:14 SMARTCAST_IMPOSSIBLE@16:13 SMARTCAST_IMPOSSIBLE@24:13 UNSAFE_CALL@32:15 SMARTCAST_IMPOSSIBLE@33:9 SMARTCAST_IMPOSSIBLE@38:9 SMARTCAST_IMPOSSIBLE@39:9 UNSAFE_CALL@40:20 SMARTCAST_IMPOSSIBLE@45:9 SMARTCAST_IMPOSSIBLE@46:9
class Receiver(var p: String?)

class Enclosing(var p: String?) {
    fun Receiver.writeOuter() {
        if (this.p == null) return
        this@Enclosing.p = null
        this.p.length //~ K17001 other-receiver-write-keeps-extension
        p.length //~ K17001 implicit-extension-still-narrowed
    }

    fun Receiver.guardOuter() {
        if (this@Enclosing.p != null) {
            this.p.length //~ K12004 guard-on-other-receiver
            p.length //~ K12004 guard-on-other-receiver
            this@Enclosing.p.length //~ K17001 enclosing-receiver-only
        }
    }

    fun Receiver.loop(c: Boolean) {
        if (p == null) return
        while (c) {
            this@Enclosing.p = null
            this.p.length //~ K17001 loop-write-on-other-receiver
        }
    }
}

class Same(var p: String?) {
    fun Same.distinct() {
        if (this@Same.p == null) return
        this.p.length //~ K12004 guard-on-other-receiver
        this@Same.p.length //~ K17001 same-type-dispatch-only
    }

    fun Same.checkedExtension() {
        checkNotNull(this@checkedExtension.p)
        this.p.length //~ K17001 contract-on-extension
        p.length //~ K17001 contract-on-implicit-extension
        this@Same.p.length //~ K12004 guard-on-other-receiver
    }

    fun alias() {
        if (this@Same.p == null) return
        p.length //~ K17001 dispatch-alias-bare
        this.p.length //~ K17001 dispatch-alias-this
    }
}
