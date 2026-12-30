//! verdict: javac 27.0.1.1 reject h=5f234830e0a48630 compiler.err.ref.ambiguous@6:25
class Grand { static int X; }
class Parent extends Grand {}
interface Other { int X = 1; }
class Child extends Parent implements Other {
    int read() { return X; } //~ J06003 unrelated-inherited-fields
}
class Own extends Parent implements Other {
    int X;
    int read() { return X; }
}
class Middle extends Grand { int X; }
class Leaf extends Middle { int read() { return X; } }
