//! tests: K10004 pcla-nested-revisable-callback-result
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=afc847a693848b64
interface Scope<out S : Element>
open class Element
class Specific : Element()
class Wrapped(val scope: Scope<Specific>)
fun <S : Element> consume(first: (Scope<S>.() -> Unit)?, second: (Scope<S>.() -> Unit)?) {}
fun pass(first: Scope<Specific>.() -> Unit, second: (Wrapped.() -> Unit)?) {
    consume({ first.invoke(this) }, second?.let { { Wrapped(this) } })
}
