//! verdict: javac 27.0.1.1 reject h=6a27be755ff72ccf compiler.err.not.exhaustive.details@2:47
enum E { A, B } class T { int f(E e) { return switch (e) { case A -> 1; }; } }
                                           // ^^^^^^^^^^^^^^^^^^^^^^^^^^^ J22001 enum-constant-missing
