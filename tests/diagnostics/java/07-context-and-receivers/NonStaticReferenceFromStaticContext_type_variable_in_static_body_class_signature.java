//! tests: J07001 type-variable-in-static-body-class-signature
//! verdict: javac 27.0.1.1 reject h=c8b0cef0dc8a9d5a compiler.err.non-static.cant.be.ref(-,kindname.type.variable)@10:13 compiler.err.non-static.cant.be.ref(-,kindname.type.variable)@14:13 compiler.err.non-static.cant.be.ref(-,kindname.type.variable)@20:20 compiler.err.non-static.cant.be.ref(-,kindname.type.variable)@23:13 compiler.err.non-static.cant.be.ref(-,kindname.type.variable)@28:13 compiler.err.non-static.cant.be.ref(-,kindname.type.variable)@34:20 compiler.err.non-static.cant.be.ref(-,kindname.type.variable)@36:34 compiler.err.non-static.cant.be.ref(-,kindname.type.variable)@39:13 compiler.err.non-static.cant.be.ref(-,kindname.type.variable)@44:13
// A type variable of an enclosing class or method is an instance entity: a
// local or anonymous class in a static method can't name the class's, and a
// local record, interface or enum, which is implicitly static, can't name
// the class's or the method's (JLS 6.5.5.1, 8.1.3).
class Holder<T> {
    static void inStaticMethod() {
        class Local {
            T field;
//          ^ J07001 type-variable-in-static-body-class-signature
        }
        Object anonymous = new Object() {
            T field;
//          ^ J07001 type-variable-in-static-body-class-signature
        };
    }

    void inInstanceMethod() {
        record Rec(T value) {}
//                 ^ J07001 type-variable-in-static-body-class-signature
        interface Getter {
            T get();
//          ^ J07001 type-variable-in-static-body-class-signature
        }
        enum Kind {
            ONE;
            T field;
//          ^ J07001 type-variable-in-static-body-class-signature
        }
    }

    <M> void generic() {
        record Rec(M value) {}
//                 ^ J07001 type-variable-in-static-body-class-signature
        record Bounded<X extends M>(X value) {}
//                               ^ J07001 type-variable-in-static-body-class-signature
        interface Getter {
            M get();
//          ^ J07001 type-variable-in-static-body-class-signature
        }
        enum Kind {
            ONE;
            M field;
//          ^ J07001 type-variable-in-static-body-class-signature
        }
    }
}
