//! release: 24
//! tests: J01050 closing-brace-as-if-body
//! verdict: javac 27.0.1.1 reject h=0f87fbc996a76204 compiler.err.illegal.start.of.stmt@6:19 compiler.err.expected4@9:1
class Checks {
    void run() {
        if (true) }
//                ^ J01050 closing-brace-as-if-body
    }
}
//~^ J01027
