//! tests: J13008 raw-generic-supertype
//! verdict: javac 27.0.1.1 reject h=380a0c6756edfe5e compiler.err.does.not.override.abstract@7:1 compiler.err.does.not.override.abstract@10:1
abstract class Handler<T> {
    abstract void handle(T value);
}

class RawHandler extends Handler {}
//~^ J13008 raw-generic-supertype

class RawComparable implements Comparable {}
//~^ J13008 raw-generic-supertype
