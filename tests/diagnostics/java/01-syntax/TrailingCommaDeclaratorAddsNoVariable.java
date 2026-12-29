//! verdict: javac 25.0.5 reject h=8512f425701ee696 compiler.err.expected@4:19 compiler.err.cant.infer.local.var.type(compiler.misc.local.missing.init,-)@4:20 compiler.err.expected@6:19
class C {
    void m() {
        var d = 1, ; //~ J01006
//                 ^ J02002
        int e = 1, ; //~ J01006
    }
}
