//! verdict: javac 27.0.1.1 reject h=4bf83cf25a0e4f5c compiler.err.non-static.cant.be.ref(-,kindname.variable)@8:26 compiler.err.non-static.cant.be.ref(-,kindname.variable)@10:24 compiler.err.non-static.cant.be.ref(-,kindname.variable)@12:29 compiler.err.non-static.cant.be.ref(-,kindname.variable)@14:36 compiler.err.non-static.cant.be.ref(-,kindname.variable)@17:9 compiler.err.non-static.cant.be.ref(-,kindname.variable)@19:9 compiler.err.non-static.cant.be.ref(-,kindname.variable)@21:25 compiler.err.non-static.cant.be.ref(-,kindname.variable)@23:22 compiler.err.not.encl.class@28:32 compiler.err.non-static.cant.be.ref(-,kindname.variable)@30:20 compiler.err.non-static.cant.be.ref(-,kindname.variable)@32:17 compiler.err.non-static.cant.be.ref(-,kindname.variable)@34:22 compiler.err.non-static.cant.be.ref(-,kindname.variable)@36:17 compiler.err.non-static.cant.be.ref(-,kindname.variable)@38:9 compiler.err.non-static.cant.be.ref(-,kindname.variable)@40:22 compiler.err.non-static.cant.be.ref(-,kindname.variable)@42:25 compiler.err.non-static.cant.be.ref(-,kindname.variable)@44:14 compiler.err.non-static.cant.be.ref(-,kindname.variable)@47:33 compiler.err.non-static.cant.be.ref(-,kindname.variable)@51:32 compiler.err.non-static.cant.be.ref(-,kindname.variable)@57:29 compiler.err.non-static.cant.be.ref(-,kindname.variable)@59:26 compiler.err.non-static.cant.be.ref(-,kindname.variable)@61:28 compiler.err.non-static.cant.be.ref(-,kindname.variable)@67:42 compiler.err.non-static.cant.be.ref(-,kindname.variable)@69:32 compiler.err.non-static.cant.be.ref(-,kindname.variable)@73:34 compiler.err.non-static.cant.be.ref(-,kindname.variable)@76:17 compiler.err.non-static.cant.be.ref(-,kindname.variable)@78:33 compiler.err.non-static.cant.be.ref(-,kindname.variable)@86:11 compiler.err.non-static.cant.be.ref(-,kindname.variable)@88:12 compiler.err.non-static.cant.be.ref(-,kindname.variable)@90:12 compiler.err.non-static.cant.be.ref(-,kindname.variable)@92:13 compiler.err.non-static.cant.be.ref(-,kindname.variable)@103:9 compiler.err.abstract.cant.be.accessed.directly(-,kindname.method)@103:14
class Base {
    int f;
    void m() {}
}

class Outer extends Base {
    static Object self = this;
//                       ^^^^ J07001 receiver-in-static-field
    static int value = super.f;
//                     ^^^^^ J07001 receiver-in-static-field
    static int other = Outer.super.f;
//                     ^^^^^^^^^^^ J07001 receiver-in-static-field
    static Object qualified = Outer.this;
//                            ^^^^^^^^^^ J07001 receiver-in-static-field
    static {
        this.m();
//      ^^^^ J07001 receiver-in-static-block
        super.m();
//      ^^^^^ J07001 receiver-in-static-block
        Object o = Outer.this;
//                 ^^^^^^^^^^ J07001 receiver-in-static-block
        int i = Outer.super.f;
//              ^^^^^^^^^^^ J07001 receiver-in-static-block
    }

    static void run() {
        Object unrelated = Base.this;
//                         ^^^^ J07003
        Object o = this;
//                 ^^^^ J07001 receiver-in-static-method
        int i = this.f;
//              ^^^^ J07001 receiver-in-static-method
        Runnable r = this::m;
//                   ^^^^ J07001 receiver-in-static-method
        int j = super.f;
//              ^^^^^ J07001 receiver-in-static-method
        super.m();
//      ^^^^^ J07001 receiver-in-static-method
        Runnable s = super::m;
//                   ^^^^^ J07001 receiver-in-static-method
        Object p = Outer.this;
//                 ^^^^^^^^^^ J07001 receiver-in-static-method
        Outer.super.m();
//      ^^^^^^^^^^^ J07001 receiver-in-static-method
        class Local {
            Object outer = Outer.this;
//                         ^^^^^^^^^^ J07001 outer-receiver-in-body-class
        }
        Object obj = new Base() {
            void call() { Outer.super.m(); }
//                        ^^^^^^^^^^^ J07001 outer-receiver-in-body-class
        };
    }

    static class Nested {
        Object outer = Outer.this;
//                     ^^^^^^^^^^ J07001 receiver-across-static-nested-class
        int value = Outer.super.f;
//                  ^^^^^^^^^^^ J07001 receiver-across-static-nested-class
        void call() { Outer.super.m(); }
//                    ^^^^^^^^^^^ J07001 receiver-across-static-nested-class
    }

    void enclosing() {
        record R() {
            Object outer() { return Outer.this; }
//                                  ^^^^^^^^^^ J07001 outer-receiver-in-body-class
            void call() { Outer.super.m(); }
//                        ^^^^^^^^^^^ J07001 outer-receiver-in-body-class
        }
        class Local extends Base {
            static Object self = this;
//                               ^^^^ J07001 receiver-in-static-local-member
            static void call() {
                super.m();
//              ^^^^^ J07001 receiver-in-static-local-member
                Object o = Outer.this;
//                         ^^^^^^^^^^ J07001 receiver-in-static-local-member
            }
        }
    }
}

enum E {
    FIRST(this),
//        ^^^^ J07001 receiver-in-enum-argument
    SECOND(super.toString()),
//         ^^^^^ J07001 receiver-in-enum-argument
    THIRD(E.this),
//        ^^^^^^ J07001 receiver-in-enum-argument
    FOURTH(E.super.toString());
//         ^^^^^^^ J07001 receiver-in-enum-argument
    E(Object arg) {}
}

abstract class AbstractBase {
    abstract void missing();
}

abstract class Sub extends AbstractBase {
    static void run() {
        super.missing(); //~ J07005 abstract-superclass-method
//      ^^^^^ J07001 receiver-in-static-method
    }
}
