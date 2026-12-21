// A class's initialization sees its own primary constructor's parameters,
// and neither a member function's local nor another class's constructor
// parameter.
class Holder(val value: Int) {
    operator fun getValue(thisRef: Any?, property: Any?): Int = value
}

class C(given: Int) {
    fun m(): Int {
        val local = 1
        return local
    }
    val p: Int by Holder(given)
    val q: Int by Holder(local)
                      // ^^^^^ K06004
}

class D(other: Int) {
    val r: Int by Holder(other)
    val s: Int by Holder(given)
                      // ^^^^^ K06004
}
