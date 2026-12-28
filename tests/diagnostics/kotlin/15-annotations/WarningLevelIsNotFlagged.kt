//! verdict: kotlinc 2.4.20 accept h=d8aeb4b882f4a628 OPT_IN_USAGE@10:16
//! tests: K15001 warning-level
//! expect: none
@RequiresOptIn(level = RequiresOptIn.Level.WARNING)
annotation class Unstable

@Unstable
fun unstableApi() {}

fun caller() = unstableApi()
