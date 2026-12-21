//! verdict: javac 25.0.5 reject h=9d06a8c589fa2a1c compiler.err.generic.throwable@2:26
class Failure<T> extends Exception {}
                      // ^^^^^^^^^ J09007 jdk-throwable-subclass
