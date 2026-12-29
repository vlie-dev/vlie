//! verdict: kotlinc 2.4.20 reject h=df83db91a1abc10d NON_LOCAL_RETURN_NOT_ALLOWED@9:9 NON_LOCAL_RETURN_NOT_ALLOWED@10:9 NON_LOCAL_RETURN_NOT_ALLOWED@11:9 INFIX_MODIFIER_REQUIRED@11:15 NOT_YET_SUPPORTED_IN_INLINE@16:5 NON_LOCAL_RETURN_NOT_ALLOWED@17:9 NON_LOCAL_RETURN_NOT_ALLOWED@24:9 NON_LOCAL_RETURN_NOT_ALLOWED@32:13 NON_LOCAL_RETURN_NOT_ALLOWED@40:9 NON_LOCAL_RETURN_NOT_ALLOWED@45:23 NON_LOCAL_RETURN_NOT_ALLOWED@50:22
inline fun runInline(block: () -> Unit) = block()
inline fun runCrossinline(crossinline block: () -> Unit) = block()
inline fun runInlineInt(block: (Int) -> Unit) = block(1)
inline fun runCrossinlineInt(crossinline block: (Int) -> Unit) = block(1)

inline fun invokeInStandaloneLambda(block: (Int) -> Unit) {
    {
        block(1) //~ K19009 invoke-in-standalone-lambda
        block.invoke(1) //~ K19009 explicit-invoke-in-standalone-lambda
        block invoke 1 //~ K19009 infix-invoke-in-standalone-lambda
    }()
}

inline fun invokeInLocalFunction(block: () -> Unit) {
    fun inner() {
        block() //~ K19009 invoke-in-local-function
    }
    inner()
}

inline fun invokeInAnonymousFunction(block: () -> Unit) {
    val fn = fun() {
        block() //~ K19009 invoke-in-anonymous-function
    }
    fn()
}

inline fun invokeInObjectLiteral(block: () -> Unit) {
    val obj = object {
        fun call() {
            block() //~ K19009 invoke-in-object-literal
        }
    }
    obj.call()
}

inline fun invokeInCrossinlineLambda(block: () -> Unit) {
    runCrossinline {
        block() //~ K19009 invoke-in-crossinline-lambda
    }
}

inline fun passToCrossinlineParam(block: (Int) -> Unit) {
    runCrossinlineInt(block) //~ K19009 pass-to-crossinline-param
}

inline fun passInStandaloneLambda(block: (Int) -> Unit) {
    {
        runInlineInt(block) //~ K19009 pass-in-standalone-lambda
    }()
}

inline fun validDirectAndInlineCalls(block: (Int) -> Unit) {
    block(1)
    block.invoke(1)
    runInline {
        block(1)
        block.invoke(1)
    }
    runInlineInt(block)
}

inline fun validNoinlineCalls(noinline block: (Int) -> Unit) {
    {
        block(1)
        block.invoke(1)
    }()
}

inline fun validCrossinlineCalls(crossinline block: (Int) -> Unit) {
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
