//! verdict: javac 25.0.5 reject h=28415cf3b45fe1bc compiler.err.improperly.formed.type.inner.raw.param@3:23
class Wrapper<T> { class Cell<V> {} }
class C { Wrapper.Cell<Integer> c; }
       // ^^^^^^^^^^^^^^^^^^^^^ J09008 generic-inner-of-raw-outer
