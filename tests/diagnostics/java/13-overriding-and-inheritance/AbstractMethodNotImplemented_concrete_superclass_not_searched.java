//! tests: J13008 concrete-superclass-not-searched
//! verdict: javac 27.0.1.1 reject h=8061768e5f5b5bb4 compiler.err.does.not.override.abstract@10:1
// javac takes a concrete superclass as complete and searches nothing above
// it, so only the class that leaves the method unimplemented reports it,
// and its subclass doesn't.
interface Shape {
    double area();
}

class Base implements Shape {}
//~^ J13008 concrete-superclass-not-searched

class Derived extends Base {}
