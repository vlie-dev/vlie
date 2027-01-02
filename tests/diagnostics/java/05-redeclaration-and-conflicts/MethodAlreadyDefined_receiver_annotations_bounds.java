//! verdict: javac 27.0.1.1 reject h=11e78d6afc03b79f compiler.err.already.defined(-,kindname.method)@10:10 compiler.err.already.defined(-,kindname.method)@13:10 compiler.err.already.defined(-,kindname.method)@16:14 compiler.err.already.defined(-,kindname.method)@19:44 compiler.err.already.defined(-,kindname.method)@22:29 compiler.err.already.defined(-,kindname.constructor)@26:9
// Receiver parameters, type annotations, and the order of the bounds do
// not contribute to a method signature (JLS 8.4.2, 8.4.4).
import java.lang.annotation.*;
@Target({ElementType.TYPE_USE, ElementType.TYPE_PARAMETER}) @interface A {}
interface Left {}
interface Right {}
class Duplicate {
    void f(Duplicate this, int n) {}
    void f(int n) {}
//       ^ J05007 receiver
    void g(String @A [] values) {}
    void g(String[] values) {}
//       ^ J05007 annotation-on-array
    <@A X> void h(X value) {}
    <Y> void h(Y value) {}
//           ^ J05007 type-parameter-annotation
    <T extends Object & Left & Right> void i(T n) {}
    <U extends Object & Right & Left> void i(U n) {}
//                                         ^ J05007 bound-order
    <T> void j(T n) {}
    <U extends Object> void j(U n) {}
//                          ^ J05007 implicit-object-bound
    class Inner {
        Inner(Duplicate Duplicate.this, int n) {}
        Inner(int n) {}
//      ^ J05007 qualified-receiver
    }
}
