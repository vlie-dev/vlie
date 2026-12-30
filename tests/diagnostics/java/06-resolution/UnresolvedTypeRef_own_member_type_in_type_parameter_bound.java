//! tests: J06007 own-member-type-in-type-parameter-bound
//! verdict: javac 27.0.1.1 reject h=51270a3d39984f9a compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@8:31 compiler.err.cant.resolve(-,kindname.class)@15:23
// A class's member types are in scope in its body, not in its type
// parameter section, so a bound naming one names nothing, in a local class
// as in a named one (JLS 6.3).
class Holder {
    void method() {
        class Local<T extends Inner> {
//                            ^^^^^ J06007 own-member-type-in-type-parameter-bound
            class Inner {}
        }
    }
}

class Named<T extends Inner> {
//                    ^^^^^ J06007 own-member-type-in-type-parameter-bound
    class Inner {}
}
