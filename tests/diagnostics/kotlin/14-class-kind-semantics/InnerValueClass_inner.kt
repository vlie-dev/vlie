class Outer {
    @JvmInline
    inner value class Id(val v: Int)
 // ^^^^^ K14023 inner
}
