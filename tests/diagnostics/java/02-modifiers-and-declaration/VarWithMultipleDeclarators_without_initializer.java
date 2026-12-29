//! tests: J02001 beside-missing-initializers
//! verdict: javac 27.0.1.1 reject h=2188c5c8fcccdf1b compiler.err.restricted.type.not.allowed.compound@5:9 compiler.err.cant.infer.local.var.type(compiler.misc.local.missing.init,-)@5:13 compiler.err.cant.infer.local.var.type(compiler.misc.local.missing.init,-)@5:16
class C {
    void m() {
        var j, k;
        //~^ J02001 beside-missing-initializers
        //~^^ J02002
        //~^^^ J02002
    }
}
