//! tests: J02001 before-a-missing-semicolon
//! verdict: javac 27.0.1.1 reject h=538bd6bab38d543b compiler.err.restricted.type.not.allowed.compound@5:9 compiler.err.expected@5:25 compiler.err.restricted.type.not.allowed.compound@9:14 compiler.err.expected@9:30
class C {
    void m() {
        var a = 1, b = 2
//      ^ J02001 before-a-missing-semicolon
//                      ^ J01001
        int c = 3;
        for (var d = 1, e = 2) {}
//           ^ J02001 before-a-missing-semicolon
//                           ^ J01001
    }
}
