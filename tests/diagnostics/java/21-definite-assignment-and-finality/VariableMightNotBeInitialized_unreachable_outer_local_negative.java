//! tests: J21001 outer-local-read-in-unreachable-code
//! verdict: javac 27.0.1.1 reject h=c130c45c43894c68 compiler.err.unreachable.stmt@9:9
// A local declared before a `return` and never assigned is read after it,
// where every local declared before is vacuously assigned (JLS 16).
class VariableMightNotBeInitialized_unreachable_outer_local_negative {
    int f() {
        int before;
        return 0;
        return before;
//      ^ J20001 statement-after-return
    }
}
