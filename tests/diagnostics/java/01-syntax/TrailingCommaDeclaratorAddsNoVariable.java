//! verdict: javac 27.0.1.1 reject h=03fba4babad67f3c compiler.err.expected@4:19 compiler.err.cant.infer.local.var.type(compiler.misc.local.missing.init,-)@4:20 compiler.err.expected@5:19
class C {
    void m() {
        var d = 1, ; //~ J01006
        int e = 1, ; //~ J01006
    }
}
