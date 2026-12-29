enum class Status(val code: Int, val label: String) {
    ACTIVE(1, "Active"),
    INACTIVE(2)
 // ^^^^^^^^ K14027 too-few-arguments
}
