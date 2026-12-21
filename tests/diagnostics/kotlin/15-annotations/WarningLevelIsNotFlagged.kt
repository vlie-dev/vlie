//! expect: none
@RequiresOptIn
annotation class Unstable

@Unstable
fun unstableApi() {}

fun caller() = unstableApi()
