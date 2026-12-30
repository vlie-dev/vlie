//! verdict: kotlinc 2.4.20 reject h=c87bd45091fb07df UNSAFE_INFIX_CALL@7:25
//! tests: K12008 on-nullable-local
infix fun String.shout(times: Int): String = this

fun f(s: String?) {
    val greeting: String? = s
    val loud = greeting shout 3
            // ^^^^^^^^ K12008
}
