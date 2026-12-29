//! expect: none
//! verdict: javac 25.0.5 accept h=b5fbef4940987398
enum E { A, B } class C<T> { int field; int f(int p) { int local = 1; return field + p + local; } E g(E e) { return switch (e) { case A -> E.A; default -> E.B; }; } Object h(Object o) { return (T) o; } }
