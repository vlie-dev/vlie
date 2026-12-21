//! expect: none
enum class Status(vararg val codes: Int) {
    ACTIVE(1, 2, 3),
    NONE
}
