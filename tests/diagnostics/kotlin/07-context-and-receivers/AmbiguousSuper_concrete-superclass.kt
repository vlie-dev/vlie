//! tests: K07003 concrete-superclass
//! verdict: kotlinc 2.4.20 accept h=ece9c9a8f18537c0
//! expect: none
// The superclass implements `dispose`, `View` only inherits it as abstract.
interface Disposable { fun dispose() }
interface Ui { val x: Int }
interface View : Disposable
abstract class Wrapper { protected open fun dispose() {} }
class Dialog(ui: Ui) : Wrapper(), Ui by ui, View {
    public override fun dispose() {
        super.dispose()
    }
}
