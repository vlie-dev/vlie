//! verdict: kotlinc 2.5.0 reject h=5005cddd905102bf ANNOTATION_ARGUMENT_WITH_CONTROL_FLOW_NOT_SUPPORTED@19:20 RETURN_NOT_ALLOWED@19:30 ANNOTATION_ARGUMENT_MUST_BE_CONST@23:20 RETURN_NOT_ALLOWED@23:27 RETURN_NOT_ALLOWED@27:22 RETURN_NOT_ALLOWED@34:44 RETURN_NOT_ALLOWED@35:41 NON_LOCAL_RETURN_NOT_ALLOWED@48:21 NON_LOCAL_RETURN_NOT_ALLOWED@60:17
@Target(AnnotationTarget.EXPRESSION)
@Retention(AnnotationRetention.SOURCE)
annotation class Mark(val x: Int = 0)

inline fun runInline(block: () -> Unit) {
    block()
}

fun runPlain(block: () -> Unit) {
    block()
}

fun inlineAnnotated() {
    runInline(@Mark { return })
}

fun plainAnnotatedArgOutsideFrame(flag: Boolean) {
    runPlain(@Mark(if (flag) return else 0) {})
}

fun plainAnnotatedArgLambda() {
    runPlain(@Mark(eval({ return })) {}) //~ K19009
}

fun plainAnnotatedBody() {
    runPlain(@Mark { return }) //~ K19009
}

fun eval(f: () -> Unit): Int = 0

fun inLocalFunctionDefault(flag: Boolean) {
    runPlain {
        fun localDirect(x: Int = if (flag) return else 0) {} //~ K19003
        fun localLambda(x: Int = eval({ return })) {} //~ K19003
        //~^ K19009
        localDirect()
        localLambda()
    }
}

fun hostWithInnerInlineSetter() {
    val obj = object {
        var prop: () -> Unit
            get() = {}
            inline set(value) {
                {
                    value() //~ K19009
                }()
            }
    }
    obj.prop = {}
}

var outerInlineSetter: () -> Unit
    get() = {}
    inline set(value) {
        val nested = object {
            fun call() {
                value() //~ K19009
            }
        }
        nested.call()
    }
