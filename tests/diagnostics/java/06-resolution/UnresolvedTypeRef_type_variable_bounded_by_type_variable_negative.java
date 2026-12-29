//! tests: J06007 type-variable-bounded-by-type-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a2a67619c28c410b
// near miss: `U extends T` with `T extends Base` has `Base`'s member types,
// so `U.Nested` names `Base.Nested` in a local class's signature and in a
// named class's (JLS 4.4, 4.9).
class Holder {
    static class Base {
        static class Nested {}
    }

    <T extends Base, U extends T> void method() {
        class Local {
            U.Nested field;

            <V extends Base, W extends V> void take(W.Nested w) {}
        }
    }
}

class Named<T extends Holder.Base, U extends T> {
    U.Nested field;
}
