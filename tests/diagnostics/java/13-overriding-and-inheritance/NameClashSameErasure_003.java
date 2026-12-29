//! verdict: javac 27.0.1.1 reject h=8e3d20f892f751c2 compiler.err.name.clash.same.erasure@2:63
class Cell<T> {} class E { void put(Cell<E> a, int n) {} void put(Cell<Cell<E>> a, int n) {} }
                                                           // ^^^ J13009 nested-type-arguments
