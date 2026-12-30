//! verdict: javac 27.0.1.1 reject h=a930b1d2d422b3a2 compiler.err.not.exhaustive.details@6:16
class S {
    enum Color { RED, GREEN, BLUE }

    int f(Color c) {
        return switch (c) { case RED -> 1; case GREEN -> 2; };
//             ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J22001 nested-enum-constant-missing
    }
}
