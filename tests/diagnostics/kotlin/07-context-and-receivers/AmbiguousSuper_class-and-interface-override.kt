//! tests: K07003 class-and-interface
//! verdict: kotlinc 2.4.20 reject h=6bd8dad76290d85e AMBIGUOUS_SUPER@8:37
// Near miss: when both the superclass and an interface provide concrete
// implementations, an unqualified `super` call is still ambiguous.
interface View { fun dispose() {} }
abstract class Wrapper { protected open fun dispose() {} }
class Dialog : Wrapper(), View {
    public override fun dispose() { super.dispose() }
                                       // ^ K07003
}
