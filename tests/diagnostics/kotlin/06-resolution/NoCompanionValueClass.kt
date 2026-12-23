@JvmInline
value class Meters(val amount: Int)

fun f() {
    val x = Meters
         // ^^^^^^ K06009
}
