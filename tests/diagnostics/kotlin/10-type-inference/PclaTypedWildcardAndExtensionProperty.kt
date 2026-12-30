//! tests: K10003 pcla-typed-wildcard-extension-property
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=b1b9fde207512933
open class Base<T>
class Derived<T> : Base<T>()
class Target
fun <T> build(action: Derived<T>.() -> Unit): Derived<T> = TODO()
val Base<Target>.concrete get() = this
fun fromWildcard() {
    val result = build {
        val (_: Base<Target>, _: Base<Target>) = this to this
    }
    val known: Derived<Target> = result
}
fun fromProperty() {
    val result = build { this.concrete }
    val known: Derived<Target> = result
}
