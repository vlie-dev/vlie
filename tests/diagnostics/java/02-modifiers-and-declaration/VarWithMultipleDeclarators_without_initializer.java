//! tests: J02001 hides-missing-initializer
//! verdict: javac 27.0.1.1 reject h=70c427c644b372ae compiler.err.restricted.type.not.allowed.compound@5:9 compiler.err.cant.infer.local.var.type(compiler.misc.local.missing.init,-)@5:13 compiler.err.cant.infer.local.var.type(compiler.misc.local.missing.init,-)@5:16
class C {
    void m() {
        var j, k;
        //~^ J02001 hides-missing-initializer
    }
}
