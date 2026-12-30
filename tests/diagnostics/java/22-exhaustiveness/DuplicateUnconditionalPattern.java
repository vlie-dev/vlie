//! verdict: javac 27.0.1.1 reject h=7d2cdae3c95e08c5 compiler.err.duplicate.unconditional.pattern@6:18
class T {
    void a(Object o) {
        switch (o) {
            case Object obj: break;
            case Object other: break;
//               ^^^^^^^^^^^^ J22006 second-unconditional-pattern
        }
    }
}
