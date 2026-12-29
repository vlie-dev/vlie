//! tests: J02001 validator-syntax-error-in-initializer
//! verdict: javac 27.0.1.1 reject h=b8fdacd0fff0f5c0 compiler.err.expected@7:34 compiler.err.default.label.not.allowed@9:45
// javac's parser reports `new int[][2]` and `case 1, default` as syntax
// errors, which hide the compound declaration that holds them.
class C {
    void m(int i) {
        var a = 1, b = new int[][2];
//                               ^ J01091
        var c = 1, d = switch (i) { case 1, default -> 1; };
//                                          ^^^^^^^ J01081
    }
}
