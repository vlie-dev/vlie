//! options: -opt-in=p.ExperimentalApi -opt-in=p.Host.NestedApi
//! tests: K15001 compiler-option-opt-in
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=bbf4a799910fbbff
package p

@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class ExperimentalApi

class Host {
    @RequiresOptIn(level = RequiresOptIn.Level.ERROR)
    annotation class NestedApi
}

@ExperimentalApi
fun experimentalCall(): Int = 1

@Host.NestedApi
fun nestedExperimentalCall(): Int = 2

fun use(): Int = experimentalCall() + nestedExperimentalCall()
