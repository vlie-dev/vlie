//! tests: K15001 file-opt-in
//! expect: none
@file:OptIn(Unstable::class)

@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class Unstable

@Unstable
fun unstableApi() {}

fun caller() = unstableApi()
