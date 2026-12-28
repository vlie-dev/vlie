//! tests: K15001 function-opt-in
//! expect: none
@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class Unstable

@Unstable
fun unstableApi() {}

@OptIn(Unstable::class)
fun caller() = unstableApi()
