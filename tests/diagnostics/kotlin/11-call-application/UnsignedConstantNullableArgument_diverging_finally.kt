//! tests: K11003 argument-type-mismatch
//! varies: nullable unsigned branch evidence through try/finally
//! verdict: kotlinc 2.5.0 reject h=505179426b10e577 ARGUMENT_TYPE_MISMATCH@10:13 ARGUMENT_TYPE_MISMATCH@11:13
fun consume(value: ULong) {}
fun accept(value: ULong?) {}
fun fail(): Nothing = error("missing")
fun complete() {}

fun use(first: Boolean, second: Boolean, wide: ULong) {
    consume(when { first -> 7u; second -> null; else -> try { 8u } finally { fail() } }) //~ K11003
    consume(when { first -> 9u; second -> null; else -> try { wide } finally { complete() } }) //~ K11003
    accept(when { first -> 10u; second -> null; else -> try { wide } finally { fail() } })
    consume(when { first -> 11u; else -> try { wide } finally { fail() } })
}
