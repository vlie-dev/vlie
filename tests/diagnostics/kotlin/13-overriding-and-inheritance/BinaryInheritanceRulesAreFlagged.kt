//! tests: K13006 binary
//! tests: K13008 binary
//! tests: K13012 binary
//! tests: K13007 binary
//! verdict: kotlinc 2.4.20 reject h=3c452d596f846e65 MANY_INTERFACES_MEMBER_NOT_IMPLEMENTED@12:1 RETURN_TYPE_MISMATCH_ON_OVERRIDE@16:25 PROPERTY_TYPE_MISMATCH_ON_OVERRIDE@20:35 SUPER_CALL_WITH_DEFAULT_PARAMETERS@27:15
import kotlin.random.Random

interface Runs {
    fun run() {}
}

class Both : Runs, Runnable
//    ^^^^ K13006

class Typed : Runnable {
    override fun run(): Int = 0
//               ^^^ K13007
}

class Coded(override val message: Int) : Throwable()
//                       ^^^^^^^ K13008

class Seeded : Random() {
    override fun nextBits(bitCount: Int) = 0

    override fun nextBytes(array: ByteArray, fromIndex: Int, toIndex: Int): ByteArray =
        super.nextBytes(array, fromIndex)
//            ^^^^^^^^^ K13012

    override fun nextBytes(array: ByteArray): ByteArray = super.nextBytes(array)
}
