//! verdict: javac 25.0.5 reject h=5187402bcfa90fbd compiler.err.generic.array.creation@2:47
class Box<E> {} class T { Object f() { return new Box<String>[5]; } }
                                           // ^^^^^^^^^^^^^^^^^^ J09006 parameterized-element
