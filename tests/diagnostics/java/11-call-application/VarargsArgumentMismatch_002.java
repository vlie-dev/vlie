//! verdict: javac 27.0.1.1 reject h=4d08a2f4ba1e8591 compiler.err.cant.apply.symbol(compiler.misc.varargs.argument.mismatch,kindname.method)@4:23
class A {
  static String join(String sep, int... nums) { return sep; }
  String m() { return join(",", 1, "bad"); }
                   // ^^^^^^^^^^^^^^^^^^^^ J11004 after-fixed-parameter
}
