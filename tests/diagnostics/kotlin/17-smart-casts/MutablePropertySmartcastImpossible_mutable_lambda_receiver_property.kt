//! verdict: kotlinc 2.5.0 reject h=33595db9f8b355ff INITIALIZER_TYPE_MISMATCH@13:35 INITIALIZER_TYPE_MISMATCH@30:31 SMARTCAST_IMPOSSIBLE@40:13 SMARTCAST_IMPOSSIBLE@49:17 UNSAFE_CALL@51:25 SMARTCAST_IMPOSSIBLE@53:13 SMARTCAST_IMPOSSIBLE@61:21 SMARTCAST_IMPOSSIBLE@72:13 UNSAFE_CALL@74:16 UNSAFE_CALL@76:12 UNSAFE_CALL@81:14 UNSAFE_CALL@83:14 UNSAFE_CALL@85:10
// Smart casts on bare and labeled properties of lambda receivers are keyed by
// receiver identity so nested receivers of one class stay isolated, mutable
// bare properties report K17001, and loop property writes clear facts at the write.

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
                this.mut.length //~ K17001 loop-property-write
                mut = null
                this.mut.length //~ K12004 reassigned-property
            }
            this.mut.length //~ K17001 loop-property-write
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

fun loopPropertyAndLocalWrites(m: Mut, start: String?, cond: Boolean) {
    with(m) {
        if (mut == null) return@with
        do {
            mut.length //~ K17001 loop-property-write
            mut = null
            mut.length //~ K12004 reassigned-property
        } while (cond)
        mut.length //~ K12004 reassigned-property
    }
    var local = start
    if (local == null) return
    while (cond) {
        local.length //~ K12004 loop-write
        local = null
        local.length //~ K12004 reassigned-local
    }
    local.length //~ K12004 loop-write
}
