@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class Unstable

@Unstable
class UnstableApi

fun caller() {
    UnstableApi()
 // ^^^^^^^^^^^^^ K15001
}
