//! verdict: javac 27.0.1.1 reject h=cff2ca898d9fccb4 compiler.err.cant.ref.before.ctor.called@4:22 compiler.err.cant.ref.before.ctor.called@6:25
// A non-canonical record constructor has an early construction context.
record R(int value) {
    R(long n) { this(value); }
//~^ J24002 record-constructor-delegation
    R(boolean b) { this(compute()); }
//~^ J24002 record-constructor-delegation
    R(short value) { this((int)value); }
    int compute() { return 1; }
}
