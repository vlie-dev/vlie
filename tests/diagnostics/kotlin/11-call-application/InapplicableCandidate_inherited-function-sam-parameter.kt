//! tests: K11003 inherited-function-value-to-incompatible-suspend-sam
//! verdict: kotlinc 2.5.0 reject h=dce240c59fb45539 ARGUMENT_TYPE_MISMATCH@18:13 ARGUMENT_TYPE_MISMATCH@20:13
fun interface PlainCallback {
    fun apply(value: String)
}

fun interface IntCallback : (Int) -> Unit {
    override fun invoke(value: Int)
}

fun interface StringCollector {
    suspend fun accept(value: String)
}

fun collect(collector: StringCollector) {}

fun test(plain: PlainCallback, incompatible: IntCallback) {
    collect(plain)
    //~^ K11003 fun-interface-without-function-supertype
    collect(incompatible)
    //~^ K11003 inherited-function-parameter-mismatch
}
