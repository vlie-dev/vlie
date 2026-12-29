//! verdict: kotlinc 2.4.20 reject h=dffe09ff0a379e93 AMBIGUOUS_SUPER@5:28
//! tests: K07003 binary-concrete-candidate
interface Resettable { fun clear() {} }
class Derived : java.util.ArrayList<String>(), Resettable {
    override fun clear() { super.clear() }
    //                           ^^^^^ K07003
}
