//! tests: J09001 type-var-shadows-inherited-member-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f2cba4eb884f5ebf
class Base {
    static class Z {}
}
class S {
    static class T {
        static class Q {}
    }
}
class C<T extends Base> extends S {
    T.Z z;
}
