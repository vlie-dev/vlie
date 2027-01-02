//! verdict: javac 27.0.1.1 reject h=383cf758a98722a4 compiler.err.recursive.ctor.invocation@4:21
class Cycle {
    Cycle(int x) { this(1L); }
    Cycle(long x) { this(1); } //~ J24004 two-constructor-cycle
}

class NoCycle {
    NoCycle(int x) { this(1L); }
    NoCycle(long x) {}
}
