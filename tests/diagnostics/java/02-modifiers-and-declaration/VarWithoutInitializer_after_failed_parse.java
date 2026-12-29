//! tests: J02002 after-failed-parse
//! verdict: javac 27.0.1.1 reject h=8e7a82c99e0d5959 compiler.err.restricted.type.not.allowed.compound@7:9 compiler.err.cant.infer.local.var.type(compiler.misc.local.missing.init,-)@7:20 compiler.err.cant.infer.local.var.type(compiler.misc.local.missing.init,-)@10:13
// javac infers a `var` type while it attributes, which it does after the
// compound declaration failed the parse too.
class C {
    void m() {
        var a = 1, b;
//      ^^^ J02001
//                 ^ J02002
        var c;
//~^ J02002
    }
}
