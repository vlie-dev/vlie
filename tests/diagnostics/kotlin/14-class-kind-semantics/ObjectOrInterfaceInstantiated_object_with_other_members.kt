object Logger {
    fun log(msg: String) {}
}

fun make() {
    val x = Logger()
         // ^^^^^^^^ K14035 object-with-other-members
}
