//! verdict: kotlinc 2.4.20 reject h=e0d53d858f1b93dd NON_LOCAL_RETURN_NOT_ALLOWED@4:9 NON_LOCAL_RETURN_NOT_ALLOWED@12:13 NON_LOCAL_RETURN_NOT_ALLOWED@20:13 NOT_YET_SUPPORTED_IN_INLINE@25:5 NOT_YET_SUPPORTED_IN_INLINE@26:9 NON_LOCAL_RETURN_NOT_ALLOWED@27:13 NON_LOCAL_RETURN_NOT_ALLOWED@35:13
inline fun invokeFunctionN(block: Function0<Unit>) {
    {
        block() //~ K19009 invoke-function-n-in-standalone-lambda
    }()
}

inline var inlineProp: () -> Unit
    get() = {}
    set(value) {
        {
            value() //~ K19009 invoke-inline-property-setter-param
        }()
    }

var inlineSetterProp: () -> Unit
    get() = {}
    inline set(value) {
        {
            value() //~ K19009 invoke-inline-setter-param
        }()
    }

inline fun invokeInLocalClass(block: () -> Unit) {
    class Local {
        fun call() {
            block() //~ K19009 invoke-in-local-class
        }
    }
    Local().call()
}

inline fun forwardToStdlibRunInStandaloneLambda(block: () -> Unit) {
    {
        run(block) //~ K19009 forward-to-stdlib-run-in-standalone-lambda
    }()
}
