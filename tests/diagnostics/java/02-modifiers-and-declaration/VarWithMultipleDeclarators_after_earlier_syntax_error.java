//! verdict: javac 27.0.1.1 reject h=e768b917f1fe71a4 compiler.err.illegal.start.of.expr@6:21 compiler.err.restricted.type.not.allowed.compound@8:3 compiler.err.cant.infer.local.var.type(compiler.misc.local.missing.init,-)@8:14
// A syntax error on an earlier line hides nothing after it, though the
// declaration starts at a smaller column.
class C {
    void m() {
        int x = 1 + ;
//                  ^ J01008
  var a = 1, b;
//^ J02001 after-earlier-syntax-error
//           ^ J02002
    }
}
