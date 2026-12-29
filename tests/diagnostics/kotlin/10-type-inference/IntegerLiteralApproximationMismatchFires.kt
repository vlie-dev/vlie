//! verdict: kotlinc 2.4.20 reject h=27c95f6443ac932c INITIALIZER_TYPE_MISMATCH@8:23 INITIALIZER_TYPE_MISMATCH@9:32 INITIALIZER_TYPE_MISMATCH@10:32 INITIALIZER_TYPE_MISMATCH@11:33
// Integer literal arguments that do not fit their target integer type or
// signedness fail the initializer check once, matching kotlinc.
fun <T> id(x: T): T = x
fun <T> pick(a: T, b: T): T = a

fun literalMismatches() {
    val tooWide: Byte = id(300) //~ K08001
    val signedToUnsigned: UInt = id(1) //~ K08001
    val unsignedToSigned: Long = id(1u) //~ K08001
    val nullableToNonNull: Long = pick(1, null) //~ K08001
}
