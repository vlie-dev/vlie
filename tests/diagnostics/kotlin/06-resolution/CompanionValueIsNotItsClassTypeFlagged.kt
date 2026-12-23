class Holder {
    companion object
}

fun f() {
    val s: String = String
                 // ^^^^^^ K08001
    val h: Holder = Holder
                 // ^^^^^^ K08001
}
