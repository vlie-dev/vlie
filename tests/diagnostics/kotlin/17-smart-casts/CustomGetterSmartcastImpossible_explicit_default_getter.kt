//! expect: none
//! tests: K17002 explicit-default-getter
class C {
    val x: String? = null
        get
    fun length(): Int {
        if (x != null) return x.length
        return 0
    }
}
