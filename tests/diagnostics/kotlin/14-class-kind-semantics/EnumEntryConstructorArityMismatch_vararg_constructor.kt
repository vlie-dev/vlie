//! expect: none
//! tests: K14027 vararg-constructor
enum class Status(vararg val codes: Int) {
    ACTIVE(1, 2, 3),
    NONE
}
