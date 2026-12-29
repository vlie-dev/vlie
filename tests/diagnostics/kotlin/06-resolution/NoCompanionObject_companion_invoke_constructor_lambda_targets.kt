//! tests: K06009 companion-invoke-constructor-lambda-targets
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=3d474bff99377159
class PrivateFactory private constructor(val f: (Int) -> Int) {
    companion object {
        operator fun invoke(f: (String) -> Int): Int = f("abc")
    }
}
sealed class SealedFactory(val f: (Int) -> Int) {
    companion object {
        operator fun invoke(f: (String) -> Int): Int = f("abc")
    }
}
class OverloadedFactory(val count: Int) {
    companion object {
        operator fun invoke(f: (String) -> Int): Int = f("abc")
    }
}
val hidden: Int = PrivateFactory { it.length }
val sealed: Int = SealedFactory { value -> value.length }
val overload: Int = OverloadedFactory { it.length }
