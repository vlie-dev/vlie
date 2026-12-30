//! verdict: javac 27.0.1.1 reject h=0ccb9a8984c147f1 compiler.err.generic.array.creation@2:34
class T<E> { Object f() { return new E[3]; } }
                              // ^^^^^^^^ J09006 type-variable-element
