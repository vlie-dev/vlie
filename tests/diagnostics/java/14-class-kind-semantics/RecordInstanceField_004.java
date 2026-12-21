//! verdict: javac 25.0.5 reject h=a49062265f1797f0 compiler.err.record.cannot.declare.instance.fields@2:29
record R(int x) { final int y = 0; }
//                          ^ J14006 final-instance-field
