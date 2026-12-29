//! expect: none
inline fun runInline(block: () -> Unit) = block()
inline fun runInlineInt(block: (Int) -> Unit) = block(1)
inline fun runCrossinlineInt(crossinline block: (Int) -> Unit) = block(1)

inline fun invokeDirectlyAndInInlineLambda(block: (Int) -> Unit) {
    block(1)
    block.invoke(1)
    runInline {
        block(1)
        block.invoke(1)
    }
    runInlineInt(block)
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

inline fun invokeNullableFunctionParam(block: ((Int) -> Unit)?) {
    {
        block?.invoke(1)
    }()
}
