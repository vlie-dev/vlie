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
            this.p.length
            p.length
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
        this.p.length
        this@Same.p.length //~ K17001 same-type-dispatch-only
    }

    fun Same.checkedExtension() {
        checkNotNull(this@checkedExtension.p)
        this.p.length //~ K17001 contract-on-extension
        p.length //~ K17001 contract-on-implicit-extension
        this@Same.p.length
    }

    fun alias() {
        if (this@Same.p == null) return
        p.length //~ K17001 dispatch-alias-bare
        this.p.length //~ K17001 dispatch-alias-this
    }
}
