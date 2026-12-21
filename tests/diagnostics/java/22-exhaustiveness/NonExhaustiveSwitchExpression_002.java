//! verdict: javac 25.0.5 reject h=0451b22ce9d250b0 compiler.err.not.exhaustive@2:70
enum Color { RED, GREEN, BLUE } class T { String f(Color c) { return switch (c) { case RED -> "r"; case GREEN -> "g"; }; } }
                                                                  // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J22001 enum-constant-missing
