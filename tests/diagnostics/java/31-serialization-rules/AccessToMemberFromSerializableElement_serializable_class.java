//! tests: J31016 serializable-class-and-its-local-classes
//! options: -XDwarnOnAccessToMembers
//! verdict: javac 27.0.1.1 accept h=9ad95d9d17e8f928 compiler.warn.access.to.member.from.serializable.element@9:10 compiler.warn.access.to.member.from.serializable.element@11:36 compiler.warn.access.to.member.from.serializable.element@13:31 compiler.warn.access.to.member.from.serializable.element@15:29
import java.io.Serializable;
class Owner { String f; void g() {} }
class Holder implements Serializable {
    Owner o = new Owner();
    void m() {
        o.f = "";
//      ^^^ J31016 serializable-class-and-its-local-classes
        new Object() { void n() { o.g(); } };
//                                ^^^^^ J31016 serializable-class-and-its-local-classes
        class L { void k() { o.g(); } }
//                           ^^^^^ J31016 serializable-class-and-its-local-classes
        Runnable r = () -> o.g();
//                         ^^^^^ J31016 serializable-class-and-its-local-classes
    }
    class Inner { void p() { o.g(); } }
    static class Nested { void q(Owner w) { w.g(); } }
}
