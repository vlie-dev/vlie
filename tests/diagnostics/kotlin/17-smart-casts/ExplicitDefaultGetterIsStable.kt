//! expect: none
class C {
    val x: String? = null
        get
    fun length(): Int {
        if (x != null) return x.length
        return 0
    }
}
