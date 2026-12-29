//! verdict: javac 27.0.1.1 reject h=5df18b36530d5028 compiler.err.duplicate.case.label@6:18
class T {
    void a(Integer i) {
        switch (i) {
            case null -> {}
            case null, default -> {}
//          ^^^^^^^^^ J22004 repeated-null-label
        }
    }
}
