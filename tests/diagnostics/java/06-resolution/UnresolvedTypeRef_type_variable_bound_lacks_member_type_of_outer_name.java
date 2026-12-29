//! tests: J06007 type-variable-bound-lacks-member-type
//! verdict: javac 27.0.1.1 reject h=95b484b62429813d compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@9:10
class Base {}
class O {
    static class T {
        static class Q {}
    }
    static class C<T extends Base> {
        T.Q q;
        //~^ J06007 type-variable-bound-lacks-member-type
    }
}
