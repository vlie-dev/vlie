//! tests: K19009 vararg-lambda-rejects-non-local-return
//! verdict: kotlinc 2.5.0 reject h=d4c19cf6657204d1 RETURN_NOT_ALLOWED@16:19
inline fun runInline(block: () -> Unit) {
    block()
}

fun runVararg(vararg blocks: () -> Unit) {
    for (b in blocks) b()
}

fun testVarargAndTrailingInline(flag: Boolean): Int {
    runInline {
        if (flag) return 1
    }
    runVararg({
        if (flag) return 2 //~ K19009 vararg-lambda-rejects-non-local-return
    })
    return 0
}
