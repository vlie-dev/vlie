//! verdict: kotlinc 2.5.0 accept h=ef7538e7d7fa4b46 RETURN_VALUE_NOT_USED@21:5 RETURN_VALUE_NOT_USED@22:5 NOTHING_TO_INLINE@25:1 NOTHING_TO_INLINE@50:1 RETURN_VALUE_NOT_USED@51:5
//! expect: none
//! tests: K19009 invoke-in-inline-context
inline fun runInline(block: () -> Unit) = block()
inline fun runInlineNamed(other: Int, block: () -> Unit) = block()
inline fun runInlineInt(block: (Int) -> Unit) = block(1)
inline fun runCrossinlineInt(crossinline block: (Int) -> Unit) = block(1)

inline fun invokeDirectlyAndInInlineLambda(block: (Int) -> Unit) {
    block(1)
    block.invoke(1)
    runInline {
        block(1)
        block.invoke(1)
    }
    runInlineNamed(block = { block(1) }, other = 0)
    runInlineInt(block)
}

inline fun invokeInInlineArrayConstructors(n: Int, block: (Int) -> Int) {
    Array(n) { block(it) }
    IntArray(n) { block(it) }
}

inline fun invokeNoinlineInStandaloneLambda(noinline block: (Int) -> Unit) {
    {
        block(1)
        block.invoke(1)
    }()
}

inline fun invokeCrossinlineInNonInlineContexts(crossinline block: (Int) -> Unit) {
    {
        block(1)
        block.invoke(1)
    }()
    val fn = fun() {
        block(1)
    }
    fn()
    val obj = object {
        fun call() {
            block(1)
        }
    }
    obj.call()
    runCrossinlineInt(block)
}

inline fun invokeNoinlineNullableFunctionParam(noinline block: ((Int) -> Unit)?) {
    {
        block?.invoke(1)
    }()
}
