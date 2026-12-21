//! expect: none
enum class Status(val code: Int, val label: String = "unknown") {
    ACTIVE(1),
    INACTIVE(2, "Inactive")
}
