//! verdict: kotlinc 2.4.20 reject h=1a6708734705acbe AMBIGUOUS_SUPER@9:24
//! varies: annotated direct supertype
@Target(AnnotationTarget.TYPE)
annotation class Mark

interface A { fun f() {} }
interface B { fun f() {} }
class C : @Mark A, B {
    override fun f() { super.f() } //~ K07003
}
