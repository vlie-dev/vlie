@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class Unstable

@Unstable
fun unstableApi() {}

fun caller() = unstableApi()
            // ^^^^^^^^^^^^^ K15001 top-level-call
