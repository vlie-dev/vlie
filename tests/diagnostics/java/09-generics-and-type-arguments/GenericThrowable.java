//! verdict: javac 25.0.5 reject h=feae9ee29dea8d0b compiler.err.generic.throwable@2:26
class MyError<T> extends Exception {}
                      // ^^^^^^^^^ J09007 throwable-subclass
