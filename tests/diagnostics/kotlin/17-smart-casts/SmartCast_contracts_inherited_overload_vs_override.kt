//! verdict: kotlinc 2.5.0 reject h=12ba6b9d037814ea SMARTCAST_IMPOSSIBLE@18:18 SMARTCAST_IMPOSSIBLE@47:16
open class Base {
    var saved: (() -> Unit)? = null
    fun use(n: Int, block: () -> Unit) {
        saved = block
    }
}

class Sub : Base() {
    inline fun use(s: String, block: () -> Unit) {
        block()
    }
}

fun escapingInheritedOverload(sub: Sub, s: String?): Int {
    var x = s
    if (x == null) return 0
    sub.use(1) { x.length } //~ K17005
    x = null
    return 0
}

fun inlineOverloadIsClean(sub: Sub, s: String?): Int {
    var x = s
    if (x == null) return 0
    sub.use("ok") { x.length }
    x = null
    return 0
}

open class Base2 {
    var saved: (() -> Unit)? = null
    open fun run2(block: () -> Unit) {
        saved = block
    }
}

class Sub2 : Base2() {
    override fun run2(block: () -> Unit) {
        block()
    }
}

fun overrideStillEscapes(sub: Sub2, s: String?): Int {
    var x = s
    if (x == null) return 0
    sub.run2 { x.length } //~ K17005
    x = null
    return 0
}
