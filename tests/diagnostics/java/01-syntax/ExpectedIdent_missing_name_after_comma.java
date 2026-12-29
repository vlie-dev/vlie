//! verdict: javac 25.0.5 reject h=00fe7f38c1668c1d compiler.err.expected@4:19 compiler.err.cant.infer.local.var.type(compiler.misc.local.missing.init,-)@4:20 compiler.err.expected@5:19
class C {
    void m() {
        var d = 1, ; //~ J01006 missing-name-after-comma
        int e = 1, ; //~ J01006 missing-name-after-comma
    }
}
