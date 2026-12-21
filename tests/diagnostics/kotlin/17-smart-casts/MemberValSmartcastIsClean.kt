//! expect: none
class C {
    val x: String? = null
    fun f(): Int {
        if (x != null) {
            return x.length
        }
        return 0
    }
}
