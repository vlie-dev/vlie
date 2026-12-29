//! tests: K15001 marked-class-member
@RequiresOptIn
annotation class Unstable

@Unstable
class Api {
    fun call() {}
}

@OptIn(Unstable::class)
fun make() = Api()

fun caller() {
    make().call() //~ K15001
}
