//! tests: K10004 lambda-return-overload-integer-context
//! varies: transparent annotations at nested and top-level numeric exits
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=8f6a233a17543084
@OptIn(kotlin.experimental.ExperimentalTypeInference::class)
@OverloadResolutionByLambdaReturnType
fun choose(f: () -> Long?): Long? = f()

@JvmName("chooseText")
@OptIn(kotlin.experimental.ExperimentalTypeInference::class)
@OverloadResolutionByLambdaReturnType
fun choose(f: () -> String?): String? = f()

fun top(flag: Boolean): Long? = choose { @Suppress("UNUSED_EXPRESSION") if (flag) 7 else null }
fun nested(flag: Boolean, inner: Boolean): Long? = choose {
    if (flag) @Suppress("UNUSED_EXPRESSION") (if (inner) 7 else null) else 5
}
fun explicit(flag: Boolean): Long? = choose {
    return@choose @Suppress("UNUSED_EXPRESSION") (if (flag) 7 else null)
}
