//! verdict: javac 25.0.5 reject h=951dfd63adc4b8c6 compiler.err.cant.apply.symbol(compiler.misc.varargs.argument.mismatch,kindname.method)@4:14
class A {
  static void all(String... ss) {}
  void m() { all("a", 42); }
          // ^^^^^^^^^^^ J11004 varargs-only-parameter
}
