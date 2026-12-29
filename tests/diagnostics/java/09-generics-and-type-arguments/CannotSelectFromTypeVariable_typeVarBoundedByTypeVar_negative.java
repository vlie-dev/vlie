//! tests: J09001 type-var-bounded-by-type-var
//! expect: none
//! verdict: javac 27.0.1.1 accept h=90b4516179c65e1b
class Base {
    static class Z {}
}
class C<T extends Base, U extends T> {
    U.Z z;
}
