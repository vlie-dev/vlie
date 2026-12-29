//! tests: K12004 repeat-unknown-kind
fun stdlibRun(x: String?): Int {
    run { x!! }
    return x.length //~ K12004 run-assertion
}

fun stdlibApply(y: String, x: String?): Int {
    y.apply { requireNotNull(x) }
    return x.length //~ K12004 apply-require-not-null
}

fun stdlibAlso(y: String, x: String?): Int {
    y.also { checkNotNull(x) }
    return x.length //~ K12004 also-check-not-null
}

fun stdlibLet(y: String, x: String?): Int {
    y.let { x!! }
    return x.length //~ K12004 let-assertion
}

fun stdlibWith(y: String, x: String?): Int {
    with(y) { x!! }
    return x.length //~ K12004 with-assertion
}

fun stdlibRunNonLocalReturn(x: String?): Int {
    run { if (x == null) return 0 }
    return x.length //~ K12004 run-non-local-return
}

fun safeLetDoesNotLeak(y: String?, x: String?) {
    y?.let { x!! }
    x.length //~ K12004 safe-let
}

fun repeatDoesNotLeak(n: Int, x: String?) {
    repeat(n) { x!! }
    x.length //~ K12004 repeat-unknown-kind
}

fun stdlibRunLabeledLocalReturn(x: String?) {
    run { if (x == null) return@run }
    x.length //~ K12004 run-labeled-local-return
}

fun stdlibRunExplicitLabelLocalReturn(x: String?) {
    run lbl@{ if (x == null) return@lbl }
    x.length //~ K12004 run-explicit-label-local-return
}

fun stdlibRunAnonFunLocalReturn(x: String?) {
    run(fun() { if (x == null) return })
    x.length //~ K12004 run-anon-fun-local-return
}

fun stdlibRunLabeledReturnDoesNotDivergeIfBranch(c: Boolean, x: String?): Int {
    if (x == null) {
        run {
            if (c) return@run
            return 0
        }
    }
    return x.length //~ K12004 run-labeled-return-branch-completes
}

fun stdlibRunNarrowBeforeLabeledReturn(c: Boolean, x: String?): Int {
    run {
        x!!
        if (c) return@run
    }
    return x.length //~ K12004 run-assertion-before-return
}

fun stdlibNestedLetReturnToOuterRun(y: String, x: String?): Int {
    run {
        y.let {
            if (x == null) return@run
        }
        val innerLength = x.length //~ K12004 nested-let-exit
    }
    return x.length //~ K12004 nested-return-to-outer-run
}

fun stdlibWithReorderedNamedBlockDoesNotLeak(y: String, x: String?): Int {
    with(block = { x!! }, receiver = y)
    return x.length //~ K12004 with-named-block
}

fun stdlibWithReorderedNamedReceiverLambdaDoesNotLeak(x: String?) {
    with(block = {}, receiver = { x!! })
    x.length //~ K12004 with-named-receiver-lambda
}

fun stdlibRunKeepsEntryFacts(x: String?, y: String?): Int {
    if (x == null) return 0
    run {
        y!!
        x.length + y.length
    }
    return x.length
}
