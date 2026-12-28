//! verdict: kotlinc 2.4.20 reject h=7a96642fd6de76ed UNRESOLVED_REFERENCE@13:20 UNRESOLVED_REFERENCE@15:20 UNRESOLVED_REFERENCE@17:21 UNRESOLVED_REFERENCE@19:20 UNRESOLVED_REFERENCE@21:21 UNRESOLVED_REFERENCE@23:22 UNRESOLVED_REFERENCE@26:21 UNRESOLVED_REFERENCE@28:25 UNRESOLVED_REFERENCE@32:31 UNRESOLVED_REFERENCE@34:31 UNRESOLVED_REFERENCE@37:47 UNRESOLVED_REFERENCE@39:47
// ===== file: J.java =====
public class J {
    public int field;
    public void method() {}
}
// ===== file: a.kt =====
// A class's name is no instance of the class, nor of the class whose
// companion is a superclass's.
class P(val x: Int) { fun f(): Int = x }
fun P.extension(): Int = 1
fun Any.anything(): Int = 1
fun property() = P.x
//~^ K06004 instance-property
fun function() = P.f()
//~^ K06004 instance-function
fun extension() = P.extension()
//~^ K06004 extension-on-instance
fun anything() = P.anything()
//~^ K06004 extension-on-any
fun javaField() = J.field
//~^ K06004 java-instance-field
fun javaMethod() = J.method()
//~^ K06004 java-instance-method
enum class E(val n: Int) { A(1) }
fun entryName() = E.name
//~^ K06004 enum-instance-property
fun entryProperty() = E.n
//~^ K06004 enum-constructor-property
open class Base { companion object { val z = 1; fun g() = 1 } }
class Derived : Base()
fun superProperty() = Derived.z
//~^ K06004 superclass-companion-property
fun superFunction() = Derived.g()
//~^ K06004 superclass-companion-function
class WithCompanion(val y: Int) { fun h() = y; companion object }
fun besideCompanionProperty() = WithCompanion.y
//~^ K06004 instance-property-beside-companion
fun besideCompanionFunction() = WithCompanion.h()
//~^ K06004 instance-function-beside-companion
