//! tests: J09001 type-selected-in-local-class-supertype-clause
//! verdict: javac 27.0.1.1 reject h=2a3b57013513623f compiler.err.type.var.cant.be.deref@14:50
// A local class's supertypes are attributed before its type variables have
// bounds, as a named class's are, so `T.Q` there selects from nothing; its
// field and a member class's header read `T` with its bound.
class Base<X> {}

class Bound {
    static class Q {}
}

class Holder {
    void method() {
        class Sub<T extends Bound> extends Base<T.Q> {}
//~^ J09001 type-selected-in-local-class-supertype-clause
        class Reads<T extends Bound> {
            T.Q field;

            class Member extends Base<T.Q> {}
        }
    }
}
