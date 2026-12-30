//! tests: K07003 single-concrete-over-abstract
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=9e9bf679277edc73
// An unqualified `super` call selects the single concrete implementation
// when other supertypes only declare an abstract member.
interface Disposable { fun dispose() }
interface Ui { val x: Int }
interface View : Disposable
abstract class Wrapper { protected open fun dispose() {} }
class Dialog(ui: Ui) : Wrapper(), Ui by ui, View {
    public override fun dispose() { super.dispose() }
}

interface ConcreteIface { fun f() {} }
interface AbstractIface { fun f() }
class Impl : AbstractIface, ConcreteIface {
    override fun f() { super.f() }
}

interface HasProp { val x: Int }
open class BaseProp { open val x: Int = 1 }
class SubProp : HasProp, BaseProp() {
    override val x: Int get() = super.x
}
