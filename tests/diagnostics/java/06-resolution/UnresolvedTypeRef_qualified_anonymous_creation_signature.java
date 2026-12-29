//! tests: J06007 qualified-anonymous-creation-signature
//! verdict: javac 27.0.1.1 reject h=03770f599cc67c80 compiler.err.cant.resolve(-,kindname.class)@17:13 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@20:34
// An anonymous class created as `outer.new Inner() {}` extends the member
// class of the outer instance's type, so its signatures see the member types
// that class declares, and a type none of its scopes has is reported; so is
// a member class the outer instance's type doesn't declare (JLS 15.9.1).
class Outer {
    class Inner {
        class Deep {}
    }
}

class Holder {
    void method(Outer outer) {
        Object anonymous = outer.new Inner() {
            Deep inherited;
            Nope missing;
//          ^^^^ J06007 qualified-anonymous-creation-signature
        };
        Object other = outer.new Missing() {};
//~^ J06007 qualified-anonymous-creation-signature
    }
}
