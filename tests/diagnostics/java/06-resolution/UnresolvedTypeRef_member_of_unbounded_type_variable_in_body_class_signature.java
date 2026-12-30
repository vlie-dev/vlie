//! tests: J06007 member-of-unbounded-type-variable-in-body-class-signature
//! verdict: javac 27.0.1.1 reject h=78dcedca3bb4d7ee compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@9:28 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@13:28
// A type variable declared with no bound is bounded by `Object`, which has
// no member types, so `T.Missing` in a local or anonymous class's method
// names nothing (JLS 4.4, 4.9).
class Holder {
    void method() {
        class Local {
            <T> void take(T.Missing x) {}
//                          ^^^^^^^ J06007 member-of-unbounded-type-variable-in-body-class-signature
        }
        Object anonymous = new Object() {
            <T> void take(T.Missing x) {}
//                          ^^^^^^^ J06007 member-of-unbounded-type-variable-in-body-class-signature
        };
    }
}
