//! tests: K15001 class-opt-in
//! expect: none
@RequiresOptIn
annotation class Unstable

@Unstable
fun unstableApi() {}

@OptIn(Unstable::class)
class Caller {
    fun call() {
        unstableApi()
    }
}
