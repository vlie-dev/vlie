//! verdict: javac 27.0.1.1 reject h=38e3000628173d72 compiler.err.ctor.calls.not.allowed.here@7:17 compiler.err.ctor.calls.not.allowed.here@14:17
class Guarded {
    Guarded(int n) {}

    Guarded(boolean flag) {
        if (flag) {
            this(1);
//          ^ J24008 call-inside-an-if
        }
    }

    Guarded(String text) {
        {
            this(2);
//          ^ J24008 call-inside-a-nested-block
        }
    }
}
