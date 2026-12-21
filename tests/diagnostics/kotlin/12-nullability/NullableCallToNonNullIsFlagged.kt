fun find(): String? = null

fun f() {
    val x: String = find()
                 // ^^^^^^ K12001
}
