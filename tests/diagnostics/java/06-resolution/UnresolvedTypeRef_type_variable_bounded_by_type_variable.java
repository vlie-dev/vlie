//! tests: J06007 type-variable-bounded-by-type-variable
//! verdict: javac 27.0.1.1 reject h=d36297d239f1008b compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@14:14 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@17:54 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@24:6
// A type variable bounded by another type variable has the members of that
// variable's bounds (JLS 4.4, 4.9), so `U.Missing` with `U extends T` and
// `T extends Base` names a member type `Base` lacks, in a local class's
// signature as in a named class's.
class Holder {
    static class Base {
        static class Nested {}
    }

    <T extends Base, U extends T> void method() {
        class Local {
            U.Missing field;
//            ^^^^^^^ J06007 type-variable-bounded-by-type-variable

            <V extends Base, W extends V> void take(W.Missing w) {}
//                                                    ^^^^^^^ J06007 type-variable-bounded-by-type-variable
        }
    }
}

class Named<T extends Holder.Base, U extends T> {
    U.Missing field;
//    ^^^^^^^ J06007 type-variable-bounded-by-type-variable
}
