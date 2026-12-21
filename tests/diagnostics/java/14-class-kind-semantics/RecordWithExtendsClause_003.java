//! verdict: javac 25.0.5 reject h=38dd7f3546690548 compiler.err.expected@2:35
record Triple(int a, int b, int c) extends Comparable {}
                                // ^^^^^^^^^^^^^^^^^^ J14002 extends-interface
