//! tests: K15001 propagated-marker
//! expect: none
@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class Unstable

@Unstable
fun unstableApi() {}

@Unstable
fun caller() = unstableApi()
