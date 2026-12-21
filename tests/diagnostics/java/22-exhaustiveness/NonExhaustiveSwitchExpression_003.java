//! verdict: javac 25.0.5 reject h=837fd69f82185b35 compiler.err.not.exhaustive@2:57
enum Dir { N, S, E, W } class T { int f(Dir d) { return switch (d) { case N -> 0; case S -> 1; }; } }
                                                     // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J22001 enum-constant-missing
