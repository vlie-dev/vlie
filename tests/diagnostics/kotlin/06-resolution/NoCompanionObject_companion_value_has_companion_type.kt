//! verdict: kotlinc 2.4.20 accept h=96233d9f314686f3
//! tests: K06009 companion-value-has-companion-type
//! expect: none
import kotlin.time.Duration

class Holder {
    companion object Fac
}

@JvmInline
value class Meters(val amount: Int) {
    companion object
}

fun f() {
    val a: Holder.Fac = Holder
    val b: Meters.Companion = Meters
    val c: String.Companion = String
    val d: Char.Companion = Char
    val e: Int.Companion = Int
    val g: UInt.Companion = UInt
    val h: Duration.Companion = Duration
}
