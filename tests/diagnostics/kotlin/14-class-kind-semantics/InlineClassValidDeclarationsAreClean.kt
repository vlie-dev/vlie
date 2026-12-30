//! expect: none
//! verdict: kotlinc 2.5.0 accept h=648d8b365eb09df2 INLINE_CLASS_DEPRECATED@7:1 INLINE_CLASS_DEPRECATED@8:1 INLINE_CLASS_DEPRECATED@15:9 INLINE_CLASS_DEPRECATED@18:5 INLINE_CLASS_DEPRECATED@22:5
interface HasX {
    val x: Int
}

inline class A0(val x: Int)
inline class A9(final val x: Int)

@JvmInline
value class V9(override val x: Int) : HasX

class B1 {
    companion object {
        inline class C1(val x: Int)
    }

    inline class C2(val x: Int)
}

object B2 {
    inline class C3(val x: Int)
}
