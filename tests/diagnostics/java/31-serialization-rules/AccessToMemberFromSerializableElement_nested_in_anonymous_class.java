//! tests: J31016 class-nested-in-serializable-anonymous-class
//! options: -XDwarnOnAccessToMembers
//! verdict: javac 27.0.1.1 accept h=2ffb7e3f179c7a75 compiler.warn.access.to.member.from.serializable.element@11:43 compiler.warn.access.to.member.from.serializable.element@11:44 compiler.warn.access.to.member.from.serializable.element@14:38 compiler.warn.access.to.member.from.serializable.element@14:39
import java.io.Serializable;
class Owner { void g() {} }
class Plain {
    Owner o = new Owner();
    void m() {
        new Serializable() {
            void n() {
                new Object() { void x() { o.g(); } };
//                                        ^ J31016 class-nested-in-serializable-anonymous-class
//                                        ^^^^^ J31016 class-nested-in-serializable-anonymous-class
                class M { void y() { o.g(); } }
//                                   ^ J31016 class-nested-in-serializable-anonymous-class
//                                   ^^^^^ J31016 class-nested-in-serializable-anonymous-class
            }
        };
    }
    void plain() {
        new Object() { void x() { o.g(); } };
    }
}
