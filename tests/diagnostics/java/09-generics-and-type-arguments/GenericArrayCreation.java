//! verdict: javac 27.0.1.1 reject h=613fd154629a021b compiler.err.generic.array.creation@2:47
class Box<E> {} class T { Object f() { return new Box<Integer>[10]; } }
                                           // ^^^^^^^^^^^^^^^^^^^^ J09006 parameterized-element
