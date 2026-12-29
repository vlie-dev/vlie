//! tests: J02001 syntax-error-in-later-initializer
//! verdict: javac 27.0.1.1 reject h=afb61c7294fa889f compiler.err.illegal.start.of.expr@5:28
class C {
    void m() {
        var a = 1, b = 1 + ;
//                         ^ J01008
    }
}
