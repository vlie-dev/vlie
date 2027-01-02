//! verdict: javac 27.0.1.1 reject h=e061bcd065bab5b9 compiler.err.guard.not.allowed@5:32
class GuardAfterNullDefault {
    void f(Object x) {
        switch (x) {
            case null, default when true -> {}
//~^ J01082 guard-after-null-default
        }
    }
}
