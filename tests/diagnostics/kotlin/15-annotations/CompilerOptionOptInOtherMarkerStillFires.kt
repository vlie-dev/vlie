//! options: -opt-in=p.OtherApi
//! verdict: kotlinc 2.4.20 reject h=b0a8ffa720b73788 OPT_IN_USAGE_ERROR@14:18
package p

@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class ExperimentalApi

@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class OtherApi

@ExperimentalApi
fun experimentalCall(): Int = 1

fun use(): Int = experimentalCall()
//               ^^^^^^^^^^^^^^^^^^ K15001 compiler-opt-in-unrelated-marker
