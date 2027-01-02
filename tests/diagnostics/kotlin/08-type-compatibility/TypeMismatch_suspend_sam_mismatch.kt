//! tests: K08001 suspend-sam-interface-mismatch
//! verdict: kotlinc 2.5.0 reject h=b3a31e18d933d3ff CONFLICTING_INHERITED_MEMBERS@15:1 INITIALIZER_TYPE_MISMATCH@18:29 INITIALIZER_TYPE_MISMATCH@19:33 INITIALIZER_TYPE_MISMATCH@20:40 INITIALIZER_TYPE_MISMATCH@21:39 INITIALIZER_TYPE_MISMATCH@22:40
interface PlainBase {
    fun run()
}

interface SuspendBase {
    suspend fun run()
}

fun interface PlainSam : PlainBase

fun interface SuspendSam : SuspendBase

interface MixedSuspendAndPlain : PlainBase, SuspendBase

fun test(plainFn: () -> Unit, suspendFn: suspend () -> Unit) {
    val okPlain: PlainSam = plainFn
    val okSuspend: SuspendSam = suspendFn
    val okPlainToSuspend: SuspendSam = plainFn
    val badSuspendToPlain: PlainSam = suspendFn //~ K08001 suspend-sam-interface-mismatch
    val badMixed: MixedSuspendAndPlain = { } //~ K08001 suspend-sam-interface-mismatch
}
