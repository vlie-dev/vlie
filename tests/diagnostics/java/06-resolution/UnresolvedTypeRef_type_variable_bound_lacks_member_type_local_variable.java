//! tests: J06007 type-variable-bound-lacks-member-type
//! verdict: javac 27.0.1.1 reject h=dcf7a16862bf1882 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@7:10
// A local's type selects the member type from the type variable's bound,
// `Object` here, which has none named `Member`.
class Holder<T> {
    void m() {
        T.Member local = null;
        //~^ J06007 type-variable-bound-lacks-member-type
    }
}
