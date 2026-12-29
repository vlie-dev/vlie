//! tests: J06003 inherited-member-types-in-body-class-signature
//! verdict: javac 27.0.1.1 reject h=b18f75adceb5f746 compiler.err.ref.ambiguous@17:23
// A local class that implements two interfaces each declaring a member type
// `Inner` inherits both, so `Inner` in its method's signature is ambiguous,
// as it is in a named class (JLS 8.5).
class Holder {
    interface First {
        class Inner {}
    }

    interface Second {
        class Inner {}
    }

    void method() {
        class Local implements First, Second {
            void take(Inner inner) {}
//                    ^^^^^ J06003 inherited-member-types-in-body-class-signature
        }
    }
}
