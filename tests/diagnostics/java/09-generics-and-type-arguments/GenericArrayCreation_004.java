//! verdict: javac 27.0.1.1 reject h=7e54ca4fd6ac2c33 compiler.err.generic.array.creation@2:47
class Box<E> {} class T { Object f() { return new Box<? extends Number>[5]; } }
                                           // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J09006 bounded-wildcard-element
