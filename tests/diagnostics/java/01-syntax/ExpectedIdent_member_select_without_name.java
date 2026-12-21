//! tests: J01006 member-select-without-name
//! verdict: javac 25.0.5 reject h=22e418fcd2820e94 compiler.err.expected@9:31
// The selection names no member, so the missing name is the only report:
// no lookup of a member fails after it.
class Selects {
    Selects next() { return this; }

    void select() {
        Object value = next().;
//                            ^ J01006 member-select-without-name
    }
}
