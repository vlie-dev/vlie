//! tests: K11003 argument-type-mismatch
//! varies: nullable unsigned branch result must not become a non-null constant
//! verdict: kotlinc 2.5.0 reject h=5a1a00028fdaa7ba ARGUMENT_TYPE_MISMATCH@10:13 ARGUMENT_TYPE_MISMATCH@11:13
fun consume(value: ULong) {}
fun fail(): Nothing = error("missing")
fun absent(): Nothing? = null

fun use(flag: Boolean) {
    consume(if (flag) 7u else fail())
    consume(if (flag) 8u else absent()) //~ K11003
    consume(if (flag) 9u else null) //~ K11003
}
