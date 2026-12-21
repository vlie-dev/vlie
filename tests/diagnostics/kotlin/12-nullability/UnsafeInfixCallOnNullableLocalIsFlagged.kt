infix fun String.shout(times: Int): String = this

fun f(s: String?) {
    val greeting: String? = s
    val loud = greeting shout 3
            // ^^^^^^^^ K12008
}
