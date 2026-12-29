//! expect: none
//! verdict: kotlinc 2.4.20 accept h=648d8b365eb09df2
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
