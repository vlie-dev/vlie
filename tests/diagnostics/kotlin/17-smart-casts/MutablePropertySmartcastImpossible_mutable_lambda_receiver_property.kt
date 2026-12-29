//! verdict: kotlinc 2.4.20 reject h=9a48810a177580ef INITIALIZER_TYPE_MISMATCH@13:33 INITIALIZER_TYPE_MISMATCH@30:29 SMARTCAST_IMPOSSIBLE@40:13 SMARTCAST_IMPOSSIBLE@49:17 SMARTCAST_IMPOSSIBLE@59:21
// Smart casts on bare and labeled properties of lambda receivers are keyed by
// receiver identity so nested receivers of one class stay isolated, mutable
// bare properties report K17001, and loop write prepasses clear bare writes.

class P(val any: Any)
class Mut(var mut: String?)

fun nestedSameClassReceivers(a: P, b: P) {
    with(a) {
        if (any is String) {
            with(b) {
                val bad: String = any
//                                ^^^ K08001 other-lambda-receiver-not-narrowed
            }
        }
    }
    with(a) outer@{
        if (any is String) {
            with(b) {
                val ok: String = this@outer.any
            }
        }
    }
}

fun P.extensionVsLambda(b: P) {
    if (any is String) {
        with(b) {
            val bad: String = any
//                            ^^^ K08001 lambda-receiver-isolated-from-extension
            val ok: String = this@extensionVsLambda.any
        }
    }
}

fun mutableBarePropertyInLambda(m: Mut) {
    with(m) {
        if (mut != null) {
            mut.length //~ K17001 mutable-lambda-receiver-property
        }
    }
}

fun loopWritePrepassInLambda(a: Mut, b: Mut, cond: Boolean) {
    with(a) outer@{
        if (mut != null) {
            while (cond) {
                this.mut.length
                mut = null
            }
        }
    }
    with(a) outer@{
        if (mut != null) {
            with(b) {
                while (cond) {
                    mut = null
                    this@outer.mut.length //~ K17001 write-to-other-lambda-receiver-keeps-outer
                }
            }
        }
    }
}
