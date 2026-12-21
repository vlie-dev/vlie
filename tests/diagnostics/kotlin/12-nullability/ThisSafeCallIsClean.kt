//! expect: none
class Box {
    val id: Int = 0
    fun f() {
        val x = this?.id
    }
}
