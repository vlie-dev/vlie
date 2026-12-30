//! verdict: javac 27.0.1.1 reject h=7a1030fe38d83e43 compiler.err.cant.apply.symbol(compiler.misc.varargs.argument.mismatch,kindname.method)@4:20
class A {
  static int sum(int... xs) { return 0; }
  int m() { return sum(1, "x", 3); }
                // ^^^^^^^^^^^^^^ J11004 varargs-only-parameter
}
