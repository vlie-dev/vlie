//! tests: J01001 after-a-rejected-var-declaration
//! verdict: javac 27.0.1.1 reject h=81c46e39b5d3a0fb compiler.err.expected@5:27 compiler.err.illegal.start.of.expr@5:28 compiler.err.expected@8:23 compiler.err.illegal.start.of.expr@8:24 compiler.err.expected@11:27 compiler.err.illegal.start.of.expr@13:9 compiler.err.expected@15:32 compiler.err.illegal.start.of.expr@15:33 compiler.err.restricted.type.not.allowed.array@18:9 compiler.err.expected@18:31 compiler.err.illegal.start.of.expr@18:32
class C {
    void m() {
        var a = 1, b = 1 + );
//                        ^ J01001 after-a-rejected-var-declaration
//                         ^ J01008
        var c = 1, d = );
//                    ^ J01001 after-a-rejected-var-declaration
//                     ^ J01008
        var e = 1, f = 1 + // the operand is on the next line
//                        ^ J01001 after-a-rejected-var-declaration
        );
//      ^ J01008
        for (var g = 1, h = 1 + ) {}
//                             ^ J01001 after-a-rejected-var-declaration
//                              ^ J01008
        var i[] = {1}, j = 1 + );
//      ^ J02003
//                            ^ J01001 after-a-rejected-var-declaration
//                             ^ J01008
    }
}
