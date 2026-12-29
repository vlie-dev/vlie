//! expect: none
//! verdict: javac 27.0.1.1 reject h=454f648b74d8b477 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@3:140 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@3:154
enum E { A, B } class C<T> { int field; int f(int p) { int local = 1; return field + p + local; } E g(E e) { return switch (e) { case A -> A; default -> B; }; } Object h(Object o) { return (T) o; } }
