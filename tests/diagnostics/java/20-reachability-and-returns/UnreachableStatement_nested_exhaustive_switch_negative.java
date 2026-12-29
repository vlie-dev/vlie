//! tests: J20001 case-label-after-nested-switch
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8e13adb5f752a604
// JLS §14.21: a case group with no `break` that falls into a fully
// exhaustive nested switch (every arm returns or throws, no escaping
// `break`) never completes normally either — so the *next* case group is
// still reached only via the outer switch's own dispatch, not fallthrough,
// and its statements stay reachable.
enum StackSize {
    ZERO, SINGLE, DOUBLE;

    StackSize maximum(StackSize stackSize) {
        switch (this) {
            case ZERO:
                return stackSize;
            case SINGLE:
                switch (stackSize) {
                    case DOUBLE:
                        return stackSize;
                    case SINGLE:
                    case ZERO:
                        return this;
                    default:
                        throw new AssertionError();
                }
            case DOUBLE:
                return this;
            default:
                throw new AssertionError();
        }
    }
}
