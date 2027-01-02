//! tests: K10004 lambda-return-overload-integer-context
//! varies: nullable unsigned integer callback result with a null exit
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=bc6982a9f84a8d81
@OptIn(kotlin.experimental.ExperimentalTypeInference::class)
@OverloadResolutionByLambdaReturnType
fun choose(f: () -> ULong?): ULong? = f()

@JvmName("chooseText")
@OptIn(kotlin.experimental.ExperimentalTypeInference::class)
@OverloadResolutionByLambdaReturnType
fun choose(f: () -> String?): String? = f()

fun use(flag: Boolean): ULong? = choose { if (flag) 7u else null }
