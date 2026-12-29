//! verdict: javac 27.0.1.1 reject h=ed12136003a17452 compiler.err.improperly.formed.type.inner.raw.param@3:22
class Outer<T> { class Inner<U> {} static class SNest<W> {} }
class C { Outer.Inner<String> bad; Outer.SNest<String> ok; }
       // ^^^^^^^^^^^^^^^^^^^ J09008 generic-inner-of-raw-outer
