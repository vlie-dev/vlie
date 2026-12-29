//! tests: J02002 after-failed-parse
//! verdict: javac 27.0.1.1 reject h=f0a54d8c94d6524f compiler.err.restricted.type.not.allowed.compound@7:9 compiler.err.cant.infer.local.var.type(compiler.misc.local.missing.init,-)@7:20 compiler.err.cant.infer.local.var.type(compiler.misc.local.missing.init,-)@9:13
// javac infers a `var` type while it attributes, which it never does once
// the compound declaration failed the parse.
class C {
    void m() {
        var a = 1, b;
//      ^^^ J02001
        var c;
//~^ J02002
    }
}
