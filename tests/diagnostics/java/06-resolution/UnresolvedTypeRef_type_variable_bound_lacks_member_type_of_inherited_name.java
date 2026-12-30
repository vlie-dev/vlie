//! tests: J06007 type-variable-bound-lacks-member-type
//! verdict: javac 27.0.1.1 reject h=086ddbb3d5c5db2b compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@10:6
class Base {}
class S {
    static class T {
        static class Q {}
    }
}
class C<T extends Base> extends S {
    T.Q q;
    //~^ J06007 type-variable-bound-lacks-member-type
}
