//! tests: J15009 indirectly-local
//! tests: J15014 invalid-body-class-member-type
//! tests: J15010 generic-interface
//! tests: J15014 invalid-type-variable-member-type
//! verdict: javac 27.0.1.1 reject h=5ed677cc878be151 compiler.err.annotation.decl.not.allowed.here@9:10 compiler.err.annotation.decl.not.allowed.here@16:14 compiler.err.invalid.annotation.member.type@19:17 compiler.err.invalid.annotation.member.type@21:22 compiler.err.annotation.decl.not.allowed.here@25:18 compiler.err.annotation.decl.not.allowed.here@33:10 compiler.err.intf.annotation.cant.have.type.params@37:20 compiler.err.invalid.annotation.member.type@39:5 compiler.err.invalid.annotation.member.type@41:6
class Host {
    @interface Good {}
    Object field = new Object() {
        @interface Anonymous {}
//~^ J15009 indirectly-local
    };
    void f() {
        class Local {
            enum Choice { X }
            class Plain {}
            @interface Mark {
//~^ J15009 indirectly-local
                Choice ok();
                Plain bad();
//~^ J15014 invalid-body-class-member-type
                Plain[] alsoBad();
//~^ J15014 invalid-body-class-member-type
            }
            static class Nested {
                @interface NestedBad {}
//~^ J15009 indirectly-local
            }
        }
    }
}
enum E {
    X {
        @interface ConstantBad {}
//~^ J15009 indirectly-local
    };
}
@interface Generic<T> {
//~^ J15010 generic-interface
    T value();
//~^ J15014 invalid-type-variable-member-type
    T[] array();
//~^ J15014 invalid-type-variable-member-type
}
