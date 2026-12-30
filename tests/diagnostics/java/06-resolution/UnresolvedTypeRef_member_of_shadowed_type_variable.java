//! tests: J06007 member-of-shadowed-type-variable
//! verdict: javac 27.0.1.1 reject h=e93f3a656dfdd7c4 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@9:6
class Declares<T> {
    static class T {
        static class Known {}
    }

    T.Known known;
    T.Missing missing;
//    ^^^^^^^ J06007 member-of-shadowed-type-variable
}
