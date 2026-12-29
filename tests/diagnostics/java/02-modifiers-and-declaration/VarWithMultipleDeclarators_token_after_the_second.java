//! verdict: javac 25.0.5 reject h=15ebb7a3eddcd528 compiler.err.expected@4:27 compiler.err.illegal.start.of.expr@4:28 compiler.err.not.stmt@4:30
class C {
    void m() {
        var a = 1, b = 1 + ) x;
//                        ^ J01001
//                         ^ J01008 reported-at-the-token-after-the-second
//~^^^ J01073
    }
}
