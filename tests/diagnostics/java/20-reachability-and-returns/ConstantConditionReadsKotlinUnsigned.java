//! expect: none
// ===== file: K.kt =====
const val BYTE_MAX: UByte = 255u
const val SHORT_MAX: UShort = 65535u
const val INT_MAX: UInt = UInt.MAX_VALUE
const val LONG_MAX: ULong = ULong.MAX_VALUE
class Palette {
    companion object {
        const val ALPHA: UInt = 0xff000000u
    }
}
// ===== file: Use.java =====
class Use {
    int fromByte() { while (KKt.BYTE_MAX == -1) {} }
    int fromShort() { while (KKt.SHORT_MAX == -1) {} }
    int fromInt() { while (KKt.INT_MAX == -1) {} }
    int fromCompanion() { while (Palette.ALPHA == 0xff000000) {} }
    int fromLong() { while (KKt.LONG_MAX == -1L) {} }
}
