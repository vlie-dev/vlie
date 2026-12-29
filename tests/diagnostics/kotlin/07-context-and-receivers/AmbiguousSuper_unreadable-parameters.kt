//! tests: K07003 unreadable-parameters
//! verdict: kotlinc 2.4.20 reject h=47b52ebfa076f9c4 UNRESOLVED_REFERENCE@5:29 UNRESOLVED_REFERENCE@7:51 AMBIGUOUS_SUPER@10:56
// An unread parameter type overrides nothing: the abstract `v` of two
// arguments leaves `Grand.v` of one in `Base`'s scope.
open class Grand { fun v(a: Gone) {} }
//                          ^ K06001
abstract class Base : Grand() { abstract fun v(a: Gone, b: Int) }
//                                                ^ K06001
interface Default { fun v() {} }
abstract class Derived : Base(), Default { fun run() { super.v() } }
//                                                           ^ K07003
