enum class Status(val code: Int) {
    ACTIVE(1, "extra")
 // ^^^^^^ K14027 too-many-arguments
}
