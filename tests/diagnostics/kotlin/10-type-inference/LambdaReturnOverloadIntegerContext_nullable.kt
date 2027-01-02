//! tests: K10004 lambda-return-overload-integer-context
//! varies: nullable result with a literal and a null exit
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=ad6ad2d7e3bd43d2
@OptIn(kotlin.experimental.ExperimentalTypeInference::class)
@OverloadResolutionByLambdaReturnType
fun choose(f: () -> Long?): Long? = f()

@JvmName("chooseText")
@OptIn(kotlin.experimental.ExperimentalTypeInference::class)
@OverloadResolutionByLambdaReturnType
fun choose(f: () -> String?): String? = f()

fun use(flag: Boolean): Long? = choose { if (flag) 7 else null }
