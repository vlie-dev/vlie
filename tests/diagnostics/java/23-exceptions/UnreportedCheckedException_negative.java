//! tests: J23001 caught-by-enclosing-try
//! tests: J23001 declared-in-throws
//! tests: J23001 unchecked-throw
//! tests: J23001 precise-rethrow
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6e8d647171efee7b
class Ex extends java.lang.Exception {}
class MyRE extends java.lang.RuntimeException {}
class A {
  void g() throws Ex {}
  void caught() { try { g(); } catch (Ex e) {} }
  void declared() throws Ex { g(); }
  void unchecked() { throw new MyRE(); }
  // JLS 11.2.3 precise rethrow: `t`'s effective type narrows to what `g()`
  // can actually throw (Ex), which `rethrowThrowable`'s own `throws Ex`
  // covers, even though `t` is declared as the much broader `Throwable`.
  void rethrowThrowable() throws Ex {
    try {
      g();
    } catch (java.lang.Throwable t) {
      throw t;
    }
  }
  // Same narrowing through a multi-catch: the intersection of what `g()`
  // throws (Ex) with the catch's declared types (Ex | MyRE) is just Ex.
  void rethrowMultiCatch() throws Ex {
    try {
      g();
    } catch (Ex | MyRE e) {
      throw e;
    }
  }
}
