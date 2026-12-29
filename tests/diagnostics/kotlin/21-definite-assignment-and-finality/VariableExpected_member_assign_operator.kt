//! tests: K21003 member-assign-operator
//! expect: none
class Host {
    operator fun plusAssign(x: Int) {}

    fun addSelf() {
        this += 1
    }
}

fun host(): Host = Host()

fun addToCall() {
    host() += 1
}
