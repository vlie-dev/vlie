//! verdict: javac 25.0.5 reject h=70702e397b6ba4f5 compiler.err.generic.throwable@3:26
class Plain extends RuntimeException {}
class Derived<T> extends RuntimeException {}
                      // ^^^^^^^^^^^^^^^^ J09007 throwable-subclass
