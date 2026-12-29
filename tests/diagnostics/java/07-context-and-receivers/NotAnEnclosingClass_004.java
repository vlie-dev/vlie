//! verdict: javac 27.0.1.1 reject h=c566a03feaab2697 compiler.err.not.encl.class@2:69
class Other {} class Outer { class Inner { Object f() { return Other.this; } } }
                                                            // ^^^^^ J07003 unrelated-class
