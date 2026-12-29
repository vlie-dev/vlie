//! tests: J02001 syntax-error-in-declarators
//! verdict: javac 27.0.1.1 reject h=35acc724a60dd4bd compiler.err.expected@5:19 compiler.err.cant.infer.local.var.type(compiler.misc.local.missing.init,-)@5:20
class C {
    void m() {
        var a = 1, ;
//                ^ J01006
    }
}
