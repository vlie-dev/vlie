//! verdict: javac 25.0.5 reject h=2c78e749d18ee720 compiler.err.expected@2:27
record Point(int x, int y) extends Base {}
                        // ^^^^^^^^^^^^ J14002 extends-undeclared-name
